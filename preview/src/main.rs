//! Loopback-only preview for a single command-line input.
mod xlsx;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Query, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use clap::Parser;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
};
use tokio::{process::Command, signal};
use tower_http::services::ServeDir;

#[derive(Parser)]
#[command(about = "Read-only local PDF, Word and Excel preview")]
struct Args {
    /// Typst source to compile, or an output file to follow.
    input: Option<PathBuf>,
    #[arg(long, value_parser=["pdf","docx","xlsx"], requires="input")]
    format: Option<String>,
    #[arg(long, env = "PORT", default_value_t = 4717)]
    port: u16,
    #[arg(long)]
    site: Option<PathBuf>,
}

#[derive(Default)]
struct Snapshot {
    version: String,
    bytes: Bytes,
    map: Value,
    previous: String,
    changes: Option<Vec<Value>>,
}

struct Live {
    output: Option<PathBuf>,
    map: Option<PathBuf>,
    snapshot: Mutex<Snapshot>,
}

fn version(path: &Path) -> io::Result<String> {
    let m = path.metadata()?;
    let time = m
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    Ok(format!("{time}-{}", m.len()))
}

impl Live {
    // Retain a single immutable revision and the delta from its immediate predecessor.
    fn read(&self, from: Option<&String>, output: bool) -> io::Result<Response> {
        let Some(path) = &self.output else {
            return Ok(StatusCode::NO_CONTENT.into_response());
        };
        let mut current = self.snapshot.lock().unwrap();
        let id = version(path)?;
        if current.version != id {
            let map = if let Some(file) = &self.map {
                let map: Value = serde_json::from_slice(&std::fs::read(file)?)?;
                if map["version"] != id {
                    return Ok(StatusCode::NO_CONTENT.into_response());
                }
                map
            } else {
                Value::Null
            };
            let bytes = Bytes::from(std::fs::read(path)?);
            if id != version(path)? {
                return Ok(StatusCode::NO_CONTENT.into_response());
            }
            let changes = if !current.bytes.is_empty()
                && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("xlsx"))
            {
                xlsx::delta(&current.bytes, &bytes)
            } else {
                None
            };
            *current = Snapshot {
                version: id,
                previous: current.version.clone(),
                bytes,
                map,
                changes,
            };
        }
        if output {
            return Ok((
                [(header::ETAG, format!("\"{}\"", current.version))],
                current.bytes.clone(),
            )
                .into_response());
        }
        if from == Some(&current.version) {
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
        let changes =
            from.filter(|f| **f == current.previous).and(current.changes.as_ref());
        Ok(Json(json!({"version":current.version,"map":current.map,"changes":changes}))
            .into_response())
    }
}

async fn fetch(live: Arc<Live>, from: Option<String>, output: bool) -> Response {
    match tokio::task::spawn_blocking(move || live.read(from.as_ref(), output)).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) if e.kind() == io::ErrorKind::NotFound => {
            StatusCode::NO_CONTENT.into_response()
        }
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
async fn revision(
    State(live): State<Arc<Live>>,
    Query(mut query): Query<HashMap<String, String>>,
) -> Response {
    fetch(live, query.remove("from"), false).await
}
async fn config(State(live): State<Arc<Live>>) -> Json<Value> {
    Json(
        json!({"name":live.output.as_ref().and_then(|p|p.file_name()?.to_str()),"source":live.map.is_some()}),
    )
}
async fn shutdown() {
    #[cfg(unix)]
    {
        let mut term =
            signal::unix::signal(signal::unix::SignalKind::terminate()).unwrap();
        tokio::select! {_=term.recv()=>{},_=signal::ctrl_c()=>{}}
    }
    #[cfg(not(unix))]
    let _ = signal::ctrl_c().await;
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let bin = env::current_exe()?;
    let dir = bin.parent().unwrap();
    let site = args.site.unwrap_or_else(|| {
        let local = dir.join("site");
        if local.is_dir() {
            local
        } else {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("site")
        }
    });
    if !site.join("index.html").is_file() {
        return Err("missing viewer site, use --site".into());
    }
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", args.port)).await?;
    let host = listener.local_addr()?.to_string();
    let mut output = args.input;
    let mut map = None;
    let mut child = None;
    let mut temp = None;
    if let Some(input) = &output {
        let ext = input
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "typ" {
            let source = input.canonicalize()?;
            let workspace = tempfile::tempdir()?;
            let target = workspace
                .path()
                .join(input.file_name().unwrap())
                .with_extension(args.format.as_deref().unwrap_or("pdf"));
            let index = workspace.path().join("map.json");
            let local = dir.join(format!("typst{}", env::consts::EXE_SUFFIX));
            let cli = env::var_os("TYPST_BIN")
                .map(PathBuf::from)
                .unwrap_or_else(|| if local.is_file() { local } else { "typst".into() });
            child = Some(
                Command::new(cli)
                    .arg("watch")
                    .arg(source)
                    .arg(&target)
                    .env("TYPST_PREVIEW_MAP", &index)
                    .stdin(Stdio::null())
                    .stdout(Stdio::inherit())
                    .kill_on_drop(true)
                    .spawn()?,
            );
            temp = Some(workspace);
            output = Some(target);
            map = Some(index);
        } else if args.format.is_some()
            || !matches!(ext.as_str(), "pdf" | "docx" | "xlsx")
        {
            return Err(
                "expected .typ [--format pdf|docx|xlsx] or an output without --format"
                    .into(),
            );
        }
    }
    let live = Arc::new(Live { output, map, snapshot: Mutex::default() });
    println!("http://{host}");
    let app = Router::new()
        .route("/config", get(config))
        .route("/revision", get(revision))
        .route("/output", get(|State(live)| fetch(live, None, true)))
        .fallback_service(ServeDir::new(site))
        .with_state(live)
        .layer(middleware::from_fn(move |request: Request, next: Next| {
            let allowed = request
                .headers()
                .get(header::HOST)
                .is_some_and(|v| v == host.as_str());
            async move {
                if !allowed {
                    return StatusCode::FORBIDDEN.into_response();
                }
                let mut response = next.run(request).await;
                let headers = response.headers_mut();
                headers.insert(
                    "cross-origin-resource-policy",
                    "same-origin".parse().unwrap(),
                );
                headers.insert("x-content-type-options", "nosniff".parse().unwrap());
                headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
                response
            }
        }));
    let wait = async {
        if let Some(c) = &mut child {
            c.wait().await
        } else {
            std::future::pending().await
        }
    };
    let result = tokio::select! {
        r=axum::serve(listener,app)=>r,
        _=shutdown()=>Ok(()),
        status=wait=>Err(io::Error::other(format!("compiler stopped: {}",status?))),
    };
    if let Some(mut c) = child {
        let _ = c.kill().await;
    }
    drop(temp);
    Ok(result?)
}
