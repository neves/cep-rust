//! Server configuration from command-line arguments and environment defaults.

use super::next_arg;
#[cfg(feature = "http")]
use super::next_parsed;

/// Resolve `--host` and `--port` flags (falling back to `HOST`/`PORT` env vars).
///
/// # Errors
/// Returns an error message if an unknown flag or missing value is passed.
pub fn resolve_host_port(args: &[String]) -> Result<(String, String), String> {
    #[cfg(feature = "http")]
    {
        resolve_serve_args(args).map(|(h, p, _)| (h, p))
    }
    #[cfg(not(feature = "http"))]
    {
        let mut host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_owned());
        let mut port = std::env::var("PORT").unwrap_or_else(|_| "8080".to_owned());
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--host" => next_arg(args, &mut i, "--host")?.clone_into(&mut host),
                "--port" => next_arg(args, &mut i, "--port")?.clone_into(&mut port),
                other => return Err(format!("Opção inválida para --serve: {other}")),
            }
        }
        Ok((host, port))
    }
}

/// Resolve `--serve` flags into `(host, port, ServerConfig)`.
///
/// # Errors
/// Returns an error message if an unknown flag, missing value, or invalid `--workers` value is passed.
#[cfg(feature = "http")]
pub fn resolve_serve_args(
    args: &[String],
) -> Result<(String, String, cep_http::ServerConfig), String> {
    let mut host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_owned());
    let mut port = std::env::var("PORT").unwrap_or_else(|_| "8080".to_owned());
    let mut cfg = cep_http::ServerConfig::default();

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--host" {
            next_arg(args, &mut i, "--host")?.clone_into(&mut host);
        } else if let Some(v) = a.strip_prefix("--host=") {
            v.clone_into(&mut host);
            i += 1;
        } else if a == "--port" {
            next_arg(args, &mut i, "--port")?.clone_into(&mut port);
        } else if let Some(v) = a.strip_prefix("--port=") {
            v.clone_into(&mut port);
            i += 1;
        } else if a == "--cors" {
            cfg.cors = true;
            i += 1;
        } else if a == "--workers" {
            cfg.workers = next_parsed::<usize>(args, &mut i, "--workers")?.max(1);
        } else if let Some(v) = a.strip_prefix("--workers=") {
            cfg.workers = v
                .parse::<usize>()
                .map_err(|_| "Valor inválido para --workers".to_owned())?
                .max(1);
            i += 1;
        } else {
            return Err(
                "Opção inválida para --serve (use --host, --port, --cors, --workers)".to_owned(),
            );
        }
    }
    Ok((host, port, cfg))
}
