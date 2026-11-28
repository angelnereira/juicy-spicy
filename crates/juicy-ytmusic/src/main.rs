//! CLI `juicy-ytmusic`.
//!
//!   juicy-ytmusic auth
//!   juicy-ytmusic sync --url <url>
//!
//! Solo metadatos vía YouTube Data API v3. Nunca imprime tokens ni secrets.

use juicy_ytmusic::{auth, parse_playlist_id, summary_text, sync, DEFAULT_PLAYLIST_URL};

const USAGE: &str = "Uso: juicy-ytmusic auth | juicy-ytmusic sync --url <url>";

fn main() {
    if let Err(error) = run() {
        eprintln!("juicy-ytmusic: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("auth") => auth(),
        Some("sync") => {
            let url = parse_sync_args(&args[2..])?;
            let library = sync(&url)?;
            println!("{}", summary_text(&library));
            Ok(())
        }
        Some("-h") | Some("--help") | Some("help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("comando desconocido: {other}. {USAGE}")),
        None => Err(format!("falta el comando. {USAGE}")),
    }
}

/// Parseo minimalista de `sync --url <url>`; valida la URL antes de cualquier red.
fn parse_sync_args(args: &[String]) -> Result<String, String> {
    let mut url: Option<String> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--url" => {
                url = Some(
                    iter.next()
                        .ok_or_else(|| "--url requiere una URL".to_string())?
                        .clone(),
                );
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            other => return Err(format!("argumento desconocido: {other}. {USAGE}")),
        }
    }
    let url = url.ok_or_else(|| {
        format!("--url requerido (ejemplo: {DEFAULT_PLAYLIST_URL}). {USAGE}")
    })?;
    // Validación temprana: un playlistId inválido falla antes de leer el token.
    parse_playlist_id(&url)?;
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn sync_requires_url() {
        assert!(parse_sync_args(&args(&[])).is_err());
    }

    #[test]
    fn sync_parses_reference_url() {
        let parsed = parse_sync_args(&args(&[
            "--url",
            "https://music.youtube.com/playlist?list=PLVP5zzarzgLw&si=3T29MGOtmv5Khe1Z&drli=1",
        ]))
        .unwrap();
        assert_eq!(parse_playlist_id(&parsed).unwrap(), "PLVP5zzarzgLw");
    }

    #[test]
    fn sync_rejects_unknown_arguments() {
        assert!(parse_sync_args(&args(&["--url", "x", "--oops"])).is_err());
    }
}
