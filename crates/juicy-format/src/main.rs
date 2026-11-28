//! CLI `juicy-format`.
//!
//!   juicy-format init --name juicy-spicy --entry playlists/juicy-spicy.mix --out projects/juicy-spicy.jsmx
//!   juicy-format show <projecto.jsmx>
//!   juicy-format playlist-from-library <library.json> --out <archivo.mix>
//!
//! Sin red: la conversión solo lee la biblioteca local ya sincronizada.

use juicy_format::{
    new_project, project_summary_text, resolve_project, save_mix, save_project, MixPlaylist,
    PROJECT_FORMAT, PROJECT_VERSION,
};
use std::fs;
use std::path::PathBuf;

const USAGE: &str = "Uso:
  juicy-format init --name <nombre> --entry <ruta.mix> --out <archivo.jsmx>
  juicy-format show <archivo.jsmx>
  juicy-format playlist-from-library <library.json> --out <archivo.mix>

Ver docs/FORMATO-PROYECTO.md.";

fn main() {
    if let Err(error) = run() {
        eprintln!("juicy-format: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("init") => {
            let parsed = parse_init_args(&args[2..])?;
            let project = new_project(parsed.name, parsed.entry);
            save_project(&parsed.out, &project)?;
            println!(
                "Proyecto creado: {} ({PROJECT_FORMAT} v{PROJECT_VERSION}, entrada: {})",
                parsed.out.display(),
                project.entry
            );
            Ok(())
        }
        Some("show") => {
            let project_path = parse_show_args(&args[2..])?;
            let (project, playlists) = resolve_project(&project_path)?;
            println!("{}", project_summary_text(&project_path, &project, &playlists));
            Ok(())
        }
        Some("playlist-from-library") => {
            let parsed = parse_library_args(&args[2..])?;
            let contents = fs::read_to_string(&parsed.library).map_err(|error| {
                format!(
                    "no se pudo leer la biblioteca {}: {error} (ejecuta primero `juicy-ytmusic sync`)",
                    parsed.library.display()
                )
            })?;
            let library: juicy_ytmusic::PlaylistLibrary = serde_json::from_str(&contents)
                .map_err(|error| {
                    format!("biblioteca inválida en {}: {error}", parsed.library.display())
                })?;
            let mix = MixPlaylist::from_library(&library);
            save_mix(&parsed.out, &mix)?;
            println!(
                "Playlist .mix escrita: {} (\"{}\", {} pista(s))",
                parsed.out.display(),
                mix.name,
                mix.tracks.len()
            );
            Ok(())
        }
        Some("-h") | Some("--help") | Some("help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("comando desconocido: {other}.\n{USAGE}")),
        None => Err(format!("falta el comando.\n{USAGE}")),
    }
}

struct InitArgs {
    name: String,
    entry: String,
    out: PathBuf,
}

struct LibraryArgs {
    library: PathBuf,
    out: PathBuf,
}

/// Parseo minimalista de `init`; valida los tres flags obligatorios.
fn parse_init_args(args: &[String]) -> Result<InitArgs, String> {
    let mut name: Option<String> = None;
    let mut entry: Option<String> = None;
    let mut out: Option<PathBuf> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--name" => name = Some(take_value(&mut iter, "--name")?),
            "--entry" => entry = Some(take_value(&mut iter, "--entry")?),
            "--out" => out = Some(PathBuf::from(take_value(&mut iter, "--out")?)),
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            other => return Err(format!("argumento desconocido: {other}.\n{USAGE}")),
        }
    }
    let missing = [
        ("--name", name.is_none()),
        ("--entry", entry.is_none()),
        ("--out", out.is_none()),
    ]
    .iter()
    .filter(|(_, missing)| *missing)
    .map(|(flag, _)| *flag)
    .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(format!("faltan argumentos: {}.\n{USAGE}", missing.join(", ")));
    }
    Ok(InitArgs {
        name: name.unwrap(),
        entry: entry.unwrap(),
        out: out.unwrap(),
    })
}

/// Parseo de `show`: un único archivo `.jsmx`.
fn parse_show_args(args: &[String]) -> Result<PathBuf, String> {
    let mut paths = args.iter();
    let path = paths.next().ok_or_else(|| format!("show requiere un archivo .jsmx.\n{USAGE}"))?;
    match path.as_str() {
        "-h" | "--help" => {
            println!("{USAGE}");
            std::process::exit(0);
        }
        _ => {}
    }
    if let Some(other) = paths.next() {
        return Err(format!("argumento inesperado: {other}.\n{USAGE}"));
    }
    Ok(PathBuf::from(path))
}

/// Parseo de `playlist-from-library`. Sin ruta, usa la biblioteca local por defecto.
fn parse_library_args(args: &[String]) -> Result<LibraryArgs, String> {
    let mut library: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--out" => out = Some(PathBuf::from(take_value(&mut iter, "--out")?)),
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            other if other.starts_with('-') => {
                return Err(format!("argumento desconocido: {other}.\n{USAGE}"));
            }
            other => {
                if library.is_some() {
                    return Err(format!("argumento inesperado: {other}.\n{USAGE}"));
                }
                library = Some(PathBuf::from(other));
            }
        }
    }
    let out = out.ok_or_else(|| format!("--out requerido (archivo .mix de destino).\n{USAGE}"))?;
    let library = match library {
        Some(path) => path,
        None => juicy_ytmusic::library_path()?,
    };
    Ok(LibraryArgs { library, out })
}

fn take_value<'a>(iter: &mut impl Iterator<Item = &'a String>, flag: &str) -> Result<String, String> {
    iter.next()
        .cloned()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{flag} requiere un valor no vacío"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn parse_init_requires_all_flags() {
        assert!(parse_init_args(&args(&[])).is_err());
        assert!(parse_init_args(&args(&[
            "--name",
            "juicy-spicy",
            "--entry",
            "playlists/juicy-spicy.mix"
        ]))
        .is_err());
        let parsed = parse_init_args(&args(&[
            "--name",
            "juicy-spicy",
            "--entry",
            "playlists/juicy-spicy.mix",
            "--out",
            "projects/juicy-spicy.jsmx",
        ]))
        .unwrap();
        assert_eq!(parsed.name, "juicy-spicy");
        assert_eq!(parsed.entry, "playlists/juicy-spicy.mix");
        assert_eq!(parsed.out, PathBuf::from("projects/juicy-spicy.jsmx"));
    }

    #[test]
    fn parse_show_accepts_single_path() {
        assert!(parse_show_args(&args(&[])).is_err());
        assert!(parse_show_args(&args(&["a.jsmx", "b.jsmx"])).is_err());
        assert_eq!(
            parse_show_args(&args(&["projects/juicy-spicy.jsmx"])).unwrap(),
            PathBuf::from("projects/juicy-spicy.jsmx")
        );
    }

    #[test]
    fn parse_library_requires_out_and_rejects_unknown_flags() {
        assert!(parse_library_args(&args(&["library.json"])).is_err());
        assert!(parse_library_args(&args(&[
            "library.json",
            "--out",
            "out.mix",
            "--oops"
        ]))
        .is_err());
        let parsed = parse_library_args(&args(&[
            "library.json",
            "--out",
            "projects/playlists/juicy-spicy.mix",
        ]))
        .unwrap();
        assert_eq!(parsed.library, PathBuf::from("library.json"));
        assert_eq!(parsed.out, PathBuf::from("projects/playlists/juicy-spicy.mix"));
    }
}
