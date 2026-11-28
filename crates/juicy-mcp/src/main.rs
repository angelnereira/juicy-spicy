//! Servidor MCP stdio: una petición JSON-RPC por línea en stdin, una respuesta
//! por línea en stdout. `stdout` queda reservado al protocolo: los avisos van a
//! stderr (o no se emiten).

use juicy_mcp::{handle_line, McpServer};
use std::io::{self, BufRead, Write};

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8787;

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<(String, u16), String> {
    let mut host = DEFAULT_HOST.to_string();
    let mut port = DEFAULT_PORT;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--host" => {
                host = args
                    .next()
                    .ok_or_else(|| "--host requiere un valor".to_string())?;
            }
            "--port" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "--port requiere un valor".to_string())?;
                port = raw
                    .parse::<u16>()
                    .map_err(|e| format!("--port inválido ({raw}): {e}"))?;
            }
            "-h" | "--help" => {
                eprintln!("Uso: juicy-mcp [--host HOST] [--port PORT]");
                std::process::exit(0);
            }
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }
    Ok((host, port))
}

fn main() {
    if let Err(error) = run() {
        eprintln!("juicy-mcp: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let (host, port) = parse_args(std::env::args().skip(1))?;
    let server = if host == DEFAULT_HOST && port == DEFAULT_PORT {
        McpServer::new()
    } else {
        McpServer::with_host_port(&host, port)?
    };

    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }

        if let Some(response) = handle_line(&server, &line) {
            let encoded = serde_json::to_string(&response)
                .map_err(|e| format!("no se pudo serializar la respuesta JSON-RPC: {e}"))?;
            if writeln!(stdout, "{encoded}").is_err() || stdout.flush().is_err() {
                break;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_defaults() {
        assert_eq!(
            parse_args(std::iter::empty::<String>()).unwrap(),
            ("127.0.0.1".to_string(), 8787)
        );
    }

    #[test]
    fn port_only_keeps_the_default_host() {
        // Regresión: `--port 9000` no debe producir `127.0.0.1:8787:9000`.
        assert_eq!(
            parse_args(["--port".into(), "9000".into()]).unwrap(),
            ("127.0.0.1".to_string(), 9000)
        );
    }

    #[test]
    fn cli_parses_host_and_port() {
        assert_eq!(
            parse_args(["--host".into(), "0.0.0.0".into(), "--port".into(), "9000".into()])
                .unwrap(),
            ("0.0.0.0".to_string(), 9000)
        );
    }
}
