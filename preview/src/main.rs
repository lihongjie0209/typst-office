//! Loopback-only preview for a single command-line input.
mod native;
mod styles;
mod ws;
mod xlsx;

use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, watch};
use typst_layout::PagedDocument;
use typst_office_preview::Session;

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
    /// Compile a local .typ project in process and render PDF pages on demand.
    #[arg(long, requires = "input")]
    memory: bool,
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
    document: Option<Arc<PagedDocument>>,
    previous: String,
    changes: Option<Vec<Value>>,
}

struct Live {
    output: Option<PathBuf>,
    map: Option<PathBuf>,
    snapshot: Mutex<Snapshot>,
    memory: bool,
    events: watch::Sender<Value>,
    renders: Arc<Semaphore>,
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
        if self.memory {
            if current.version.is_empty() {
                return Ok(StatusCode::NO_CONTENT.into_response());
            }
            if output && let Some(document) = current.document.clone() {
                let tag = format!("\"{}\"", current.version);
                drop(current);
                let pdf = typst_pdf::pdf(&document, &Default::default())
                    .output
                    .map_err(|_| io::Error::other("PDF export failed"))?;
                return Ok(([(header::ETAG, tag)], pdf).into_response());
            }
        } else {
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
                        .or_else(|| styles::delta(&current.bytes, &bytes))
                } else {
                    None
                };
                *current = Snapshot {
                    version: id,
                    document: None,
                    previous: current.version.clone(),
                    bytes,
                    map,
                    changes,
                };
            }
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

// A single producer owns the compiler and publishes a complete revision at once.
// Failed compilations only change diagnostics, leaving the previous bytes usable.
fn monitor(live: Arc<Live>, source: Option<PathBuf>, format: String) {
    let mut session = if let Some(path) = source {
        match Session::new(&path) {
            Ok(s) => Some(s),
            Err(error) => {
                eprintln!("{error}");
                live.events.send_replace(json!({"version":"","error":error}));
                return;
            }
        }
    } else {
        None
    };
    let mut last_edit = None;
    let mut serial = 0u64;
    let mut file_version = String::new();
    loop {
        if let Some(session) = &mut session {
            if serial == 0 || session.changed() {
                if serial > 0 {
                    last_edit = Some(Instant::now());
                }
                serial += 1;
                let target = if format == "pdf" { "native" } else { &format };
                match session.compile(target) {
                    Ok(result) => {
                        for warning in result.warnings {
                            eprintln!("{warning}");
                        }
                        let version = format!("{}-{serial}", std::process::id());
                        let mut map = result.map;
                        map["version"] = json!(version);
                        if let Some(doc) = &result.document {
                            map["native"] = json!(true);
                            map["sizes"] = native::sizes(doc);
                        }
                        let (previous, old) = {
                            let s = live.snapshot.lock().unwrap();
                            (s.version.clone(), s.bytes.clone())
                        };
                        let changes = if format == "xlsx" && !old.is_empty() {
                            xlsx::delta(&old, &result.bytes)
                                .or_else(|| styles::delta(&old, &result.bytes))
                        } else {
                            None
                        };
                        *live.snapshot.lock().unwrap() = Snapshot {
                            version: version.clone(),
                            previous,
                            changes,
                            map,
                            bytes: Bytes::from(result.bytes),
                            document: result.document.map(Arc::new),
                        };
                        live.events.send_replace(json!({"version":version,"error":null}));
                    }
                    Err(error) => {
                        eprintln!("{error}");
                        let current = live.snapshot.lock().unwrap().version.clone();
                        live.events
                            .send_replace(json!({"version":current,"error":error}));
                    }
                }
            }
        } else if let Some(path) = &live.output {
            // CLI writes the matching sidecar last. Never announce a partial pair.
            if let Ok(id) = version(path)
                && id != file_version
                && live.map.as_ref().is_none_or(|p| {
                    std::fs::read(p)
                        .ok()
                        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                        .is_some_and(|map| map["version"] == id)
                })
            {
                file_version = id;
                live.events.send_replace(json!({"version":file_version,"error":null}));
            }
        }
        // Speed up bursts of saves, but limit metadata I/O on slow mounts.
        // The initial compile and the external CLI keep the idle cadence.
        let active = last_edit.is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        std::thread::sleep(Duration::from_millis(if active { 10 } else { 60 }));
    }
}

async fn page(
    State(live): State<Arc<Live>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let Some(number) = query.get("page").and_then(|s| s.parse::<usize>().ok()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(scale) = query.get("scale").and_then(|s| s.parse::<f32>().ok()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(permit) = live.renders.clone().acquire_owned().await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let document = {
        let snapshot = live.snapshot.lock().unwrap();
        if query.get("version") != Some(&snapshot.version) {
            return StatusCode::CONFLICT.into_response();
        }
        snapshot.document.clone()
    };
    let Some(document) = document else { return StatusCode::NOT_FOUND.into_response() };
    match tokio::task::spawn_blocking(move || {
        let _permit = permit;
        native::render(&document, number, scale)
    })
    .await
    {
        Ok(Ok(png)) => ([(header::CONTENT_TYPE, "image/png")], png).into_response(),
        Ok(Err(_)) => StatusCode::BAD_REQUEST.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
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
        json!({"name":live.output.as_ref().and_then(|p|p.file_name()?.to_str()),"source":live.memory || live.map.is_some(),"memory":live.memory}),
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
    let mut source_path = None;
    let format = args.format.clone().unwrap_or_else(|| "pdf".into());
    let mut map = None;
    let mut child = None;
    let mut temp = None;
    if let Some(input) = &output {
        let ext = input
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if args.memory {
            if ext != "typ" || !input.is_file() {
                return Err("--memory requires a .typ file".into());
            }
            source_path = Some(input.canonicalize()?);
            output = Some(input.with_extension(&format));
        } else if ext == "typ" {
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
    let live = Arc::new(Live {
        output,
        map,
        snapshot: Mutex::default(),
        memory: args.memory,
        events: watch::channel(json!({"version":"","error":null})).0,
        renders: Arc::new(Semaphore::new(2)),
    });
    if live.output.is_some() {
        let producer = live.clone();
        std::thread::Builder::new()
            .name("preview-compiler".into())
            .stack_size(16 << 20)
            .spawn(move || monitor(producer, source_path, format))?;
    }
    println!("http://{host}");
    let app = Router::new()
        .route("/config", get(config))
        .route("/events", get(ws::events))
        .route("/page", get(page))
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
