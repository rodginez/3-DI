//! Interface gráfica local: servidor HTTP em 127.0.0.1 que serve uma página com
//! visualizador 3D (three.js) e uma API JSON para gerar/editar/renderizar modelos.
//!
//! A chave da API fica somente neste processo; a página nunca a recebe.

use crate::config::{self, Overrides};
use crate::export::{self, ExportMeta, Format};
use crate::llm;
use crate::output;
use crate::pipeline::{self, AiRun, BuildOptions, Built};
use crate::prompt;
use crate::scene::Scene;
use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tiny_http::{Header, Method, Request, Response, Server};

const INDEX_HTML: &str = include_str!("ui/index.html");
const MAX_BODY: usize = 32 * 1024 * 1024;
const MAX_UPLOAD: usize = 256 * 1024 * 1024;
/// Subpasta (do diretório de saída) onde ficam os STL/3MF enviados.
const IMPORT_DIR: &str = "importados";

#[derive(Default)]
struct Job {
    status: &'static str, // running | done | error
    log: Vec<String>,
    progress: Option<(usize, f64)>,
    result: Option<Value>,
    error: Option<String>,
}

struct State {
    jobs: Mutex<HashMap<u64, Job>>,
    next_id: Mutex<u64>,
    out_dir: PathBuf,
    config_path: Option<PathBuf>,
    port: u16,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct JobRequest {
    mode: String,
    prompt: Option<String>,
    instruction: Option<String>,
    scene: Option<Value>,
    images: Vec<ImagePayload>,
    /// Para mode = "image": "silhouette" ou "relief".
    image_mode: Option<String>,
    silhouette: Option<crate::imaging::SilhouetteOptions>,
    relief: Option<crate::imaging::ReliefOptions>,
    /// Nome do arquivo de imagem (para nomear o modelo).
    image_name: Option<String>,
    /// Para mode = "import": arquivo já enviado por /api/upload e seu nome original.
    source: Option<String>,
    source_name: Option<String>,
    provider: Option<String>,
    model: Option<String>,
    base_url: Option<String>,
    effort: Option<String>,
    printer: Option<String>,
    segments: Option<usize>,
    attempts: Option<u32>,
}

#[derive(Deserialize, Default)]
struct ImagePayload {
    /// Conteúdo em base64 (aceita também data URL).
    data: String,
    /// Vista anotada pelo usuário: descrição das marcas, com coordenadas no sistema da cena.
    note: Option<String>,
}

fn nonempty(s: &Option<String>) -> Option<String> {
    s.as_ref().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

pub fn serve(config_path: Option<PathBuf>, port: u16, out_dir: PathBuf, open_browser: bool) -> Result<()> {
    // Falha cedo se a configuração for inválida.
    let cfg = config::load(&Overrides { config_path: config_path.clone(), ..Default::default() })?;
    std::fs::create_dir_all(&out_dir).with_context(|| format!("criando {}", out_dir.display()))?;
    // `absolute` (e não `canonicalize`) evita o prefixo `\\?\` em caminhos do Windows.
    let out_dir = std::path::absolute(&out_dir)?;
    let url = format!("http://127.0.0.1:{port}/");
    let server = match Server::http(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(e) => {
            // Provavelmente o app já está aberto: só abre o navegador nele.
            if open_browser && already_running(port) {
                println!("prompt3d já está em execução em {url}; abrindo o navegador.");
                open_url(&url);
                return Ok(());
            }
            bail!("não foi possível abrir a porta {port}: {e}");
        }
    };
    println!("prompt3d UI em {url}");
    println!("  modelo padrão: {} / {}", cfg.ai.provider.name(), cfg.ai.model);
    println!("  arquivos gerados em {}", out_dir.display());
    if cfg.ai.api_key.is_none() && cfg.ai.provider == config::Provider::Anthropic {
        println!("  ⚠ nenhuma chave de API configurada: informe-a na interface (ou defina {})", cfg.ai.api_key_env);
    }
    println!("  Mantenha esta janela aberta enquanto usa o app; feche-a (ou Ctrl+C) para encerrar.");
    if open_browser {
        open_url(&url);
    }
    let state = Arc::new(State {
        jobs: Mutex::new(HashMap::new()),
        next_id: Mutex::new(1),
        out_dir,
        config_path,
        port,
    });
    for req in server.incoming_requests() {
        let st = state.clone();
        std::thread::spawn(move || handle(&st, req));
    }
    Ok(())
}

fn already_running(port: u16) -> bool {
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(2))
        .build()
        .ok()
        .and_then(|c| c.get(format!("http://127.0.0.1:{port}/api/config")).send().ok())
        .is_some_and(|r| r.status().is_success())
}

fn open_url(url: &str) {
    let result = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if result.is_err() {
        println!("  abra {url} no navegador");
    }
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("cabeçalho válido")
}

fn json_response(req: Request, status: u16, body: &Value) {
    let resp = Response::from_string(body.to_string())
        .with_status_code(status)
        .with_header(header("Content-Type", "application/json; charset=utf-8"))
        .with_header(header("Cache-Control", "no-store"));
    let _ = req.respond(resp);
}

fn error_response(req: Request, status: u16, msg: &str) {
    json_response(req, status, &json!({ "error": msg }));
}

fn get_header<'a>(req: &'a Request, name: &str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn handle(st: &Arc<State>, mut req: Request) {
    // Só aceita o próprio host (protege contra DNS rebinding).
    let host_ok = matches!(get_header(&req, "Host"), Some(h) if h == format!("127.0.0.1:{}", st.port) || h == format!("localhost:{}", st.port));
    if !host_ok {
        return error_response(req, 403, "host não permitido");
    }
    let url = req.url().to_string();
    let path = url.split('?').next().unwrap_or("/").to_string();
    let method = req.method().clone();

    match (method, path.as_str()) {
        (Method::Get, "/") | (Method::Get, "/index.html") => {
            let resp = Response::from_string(INDEX_HTML)
                .with_header(header("Content-Type", "text/html; charset=utf-8"))
                .with_header(header("Cache-Control", "no-store"));
            let _ = req.respond(resp);
        }
        (Method::Get, "/api/config") => match config_json(st) {
            Ok(v) => json_response(req, 200, &v),
            Err(e) => error_response(req, 500, &format!("{e:#}")),
        },
        (Method::Post, "/api/jobs") => {
            // Cabeçalho próprio força preflight CORS (que não respondemos): outros sites não conseguem disparar jobs.
            if get_header(&req, "X-Prompt3d") != Some("1") {
                return error_response(req, 403, "requisição não permitida");
            }
            let mut body = String::new();
            if req.as_reader().take(MAX_BODY as u64 + 1).read_to_string(&mut body).is_err() || body.len() > MAX_BODY {
                return error_response(req, 400, "corpo inválido ou grande demais");
            }
            let job_req: JobRequest = match serde_json::from_str(&body) {
                Ok(j) => j,
                Err(e) => return error_response(req, 400, &format!("JSON inválido: {e}")),
            };
            let id = start_job(st, job_req);
            json_response(req, 200, &json!({ "id": id }));
        }
        (Method::Post, "/api/upload") => {
            if get_header(&req, "X-Prompt3d") != Some("1") {
                return error_response(req, 403, "requisição não permitida");
            }
            let name = percent_decode(get_header(&req, "X-File-Name").unwrap_or_default());
            let Some(format) = crate::import::ModelFormat::from_name(&name) else {
                return error_response(req, 400, "envie um arquivo .stl ou .3mf");
            };
            let mut body = Vec::new();
            if req.as_reader().take(MAX_UPLOAD as u64 + 1).read_to_end(&mut body).is_err() || body.len() > MAX_UPLOAD {
                return error_response(req, 400, &format!("arquivo inválido ou maior que {} MB", MAX_UPLOAD / (1024 * 1024)));
            }
            match store_upload(st, &name, format, &body) {
                Ok(stored) => json_response(req, 200, &json!({ "source": stored, "name": name })),
                Err(e) => error_response(req, 500, &format!("{e:#}")),
            }
        }
        (Method::Post, "/api/key") => {
            if get_header(&req, "X-Prompt3d") != Some("1") {
                return error_response(req, 403, "requisição não permitida");
            }
            let mut body = String::new();
            if req.as_reader().take(64 * 1024).read_to_string(&mut body).is_err() {
                return error_response(req, 400, "corpo inválido");
            }
            #[derive(Deserialize)]
            struct KeyReq {
                provider: Option<String>,
                key: String,
            }
            let kr: KeyReq = match serde_json::from_str(&body) {
                Ok(k) => k,
                Err(e) => return error_response(req, 400, &format!("JSON inválido: {e}")),
            };
            let ov = Overrides { config_path: st.config_path.clone(), provider: nonempty(&kr.provider), model: Some("-".into()), ..Default::default() };
            let result = config::load(&ov).and_then(|cfg| config::store_key(&cfg.ai.api_key_env, &kr.key));
            match result {
                Ok(path) => {
                    eprintln!("chave {} em {}", if kr.key.trim().is_empty() { "removida" } else { "salva" }, path.display());
                    match config_json(st) {
                        Ok(v) => json_response(req, 200, &v),
                        Err(e) => error_response(req, 500, &format!("{e:#}")),
                    }
                }
                Err(e) => error_response(req, 500, &format!("não foi possível salvar a chave: {e:#}")),
            }
        }
        (Method::Get, p) if p.starts_with("/api/jobs/") => {
            let id: u64 = match p["/api/jobs/".len()..].parse() {
                Ok(i) => i,
                Err(_) => return error_response(req, 400, "id inválido"),
            };
            let body = {
                let jobs = st.jobs.lock().unwrap();
                jobs.get(&id).map(|j| {
                    json!({
                        "status": j.status,
                        "log": j.log,
                        "progress": j.progress.map(|(c, s)| json!({"chars": c, "secs": s})),
                        "result": j.result,
                        "error": j.error,
                    })
                })
            };
            match body {
                Some(b) => json_response(req, 200, &b),
                None => error_response(req, 404, "job não encontrado"),
            }
        }
        (Method::Get, p) if p.starts_with("/files/") => serve_file(st, req, &p["/files/".len()..]),
        _ => error_response(req, 404, "não encontrado"),
    }
}

fn serve_file(st: &State, req: Request, name: &str) {
    let name = percent_decode(name);
    let valid = !name.is_empty()
        && !name.contains(['/', '\\'])
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c));
    if !valid {
        return error_response(req, 400, "nome de arquivo inválido");
    }
    let path = st.out_dir.join(&name);
    let ctype = if name.ends_with(".3mf") {
        "model/3mf"
    } else if name.ends_with(".stl") {
        "model/stl"
    } else if name.ends_with(".json") {
        "application/json"
    } else {
        return error_response(req, 404, "não encontrado");
    };
    match std::fs::read(&path) {
        Ok(bytes) => {
            let resp = Response::from_data(bytes)
                .with_header(header("Content-Type", ctype))
                .with_header(header("Content-Disposition", &format!("attachment; filename=\"{name}\"")));
            let _ = req.respond(resp);
        }
        Err(_) => error_response(req, 404, "arquivo não encontrado"),
    }
}

/// Grava o arquivo enviado em `<saída>/importados/<nome>-<hash>.<ext>` (reaproveita se já existir).
fn store_upload(st: &State, name: &str, format: crate::import::ModelFormat, bytes: &[u8]) -> Result<String> {
    // FNV-1a 64: identifica o conteúdo, evitando cópias repetidas do mesmo arquivo.
    let hash = bytes.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3));
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    let stored = format!("{}-{:08x}.{}", output::sanitize(stem), hash as u32, format.extension());
    let dir = st.out_dir.join(IMPORT_DIR);
    std::fs::create_dir_all(&dir).with_context(|| format!("criando {}", dir.display()))?;
    let path = dir.join(&stored);
    if !path.exists() {
        std::fs::write(&path, bytes).with_context(|| format!("gravando {}", path.display()))?;
    }
    Ok(stored)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn config_json(st: &State) -> Result<Value> {
    let cfg = config::load(&Overrides { config_path: st.config_path.clone(), ..Default::default() })?;
    let a = &cfg.ai;
    Ok(json!({
        "provider": a.provider.name(),
        "model": a.model,
        "base_url": a.base_url,
        "effort": a.effort,
        "efforts": config::EFFORTS,
        "attempts": a.attempts,
        "has_key": a.api_key.is_some(),
        "key_env": a.api_key_env,
        "key_source": match a.key_source { config::KeySource::Env => "env", config::KeySource::Saved => "saved", config::KeySource::None => "none" },
        "segments": cfg.output.segments,
        "printer": cfg.output.printer_name,
        "printers": cfg.output.printers.iter().map(|(n, s)| json!({"name": n, "size": s})).collect::<Vec<_>>(),
        "out_dir": st.out_dir.display().to_string(),
        "config_file": cfg.source.map(|p| p.display().to_string()),
    }))
}

fn start_job(st: &Arc<State>, req: JobRequest) -> u64 {
    let id = {
        let mut n = st.next_id.lock().unwrap();
        let id = *n;
        *n += 1;
        id
    };
    st.jobs.lock().unwrap().insert(id, Job { status: "running", ..Default::default() });
    let st2 = st.clone();
    // Pilha grande: o CSG por BSP é recursivo.
    let spawned = std::thread::Builder::new().stack_size(256 * 1024 * 1024).spawn(move || {
        let st = st2;
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_job(&st, id, req)));
        let mut jobs = st.jobs.lock().unwrap();
        let job = jobs.entry(id).or_default();
        job.progress = None;
        match outcome {
            Ok(Ok(result)) => {
                job.status = "done";
                job.result = Some(result);
            }
            Ok(Err(e)) => {
                job.status = "error";
                job.error = Some(format!("{e:#}"));
            }
            Err(_) => {
                job.status = "error";
                job.error = Some("erro interno ao processar o modelo".into());
            }
        }
    });
    if let Err(e) = spawned {
        let mut jobs = st.jobs.lock().unwrap();
        let job = jobs.entry(id).or_default();
        job.status = "error";
        job.error = Some(format!("não foi possível iniciar o job: {e}"));
    }
    id
}

fn push_log(st: &State, id: u64, line: &str) {
    eprintln!("[job {id}] {line}");
    if let Some(j) = st.jobs.lock().unwrap().get_mut(&id) {
        j.log.push(line.to_string());
    }
}

fn run_job(st: &State, id: u64, req: JobRequest) -> Result<Value> {
    let ov = Overrides {
        config_path: st.config_path.clone(),
        provider: nonempty(&req.provider),
        model: nonempty(&req.model),
        base_url: nonempty(&req.base_url),
        effort: nonempty(&req.effort),
        printer: nonempty(&req.printer),
        segments: req.segments,
        attempts: req.attempts,
        ..Default::default()
    };
    let cfg = config::load(&ov)?;
    let mut opts = BuildOptions::new(cfg.output.segments, cfg.output.printer, cfg.output.center);
    let import_dir = st.out_dir.join(IMPORT_DIR);
    let sources_base = pipeline::SourceBase::Restricted(&import_dir);
    let log = |l: &str| push_log(st, id, l);
    let progress = |chars: usize, secs: f64| {
        if let Some(j) = st.jobs.lock().unwrap().get_mut(&id) {
            j.progress = Some((chars, secs));
        }
    };

    if req.images.len() > llm::MAX_IMAGES {
        bail!("no máximo {} imagens por pedido", llm::MAX_IMAGES);
    }
    let images: Vec<llm::ImageInput> = req
        .images
        .iter()
        .enumerate()
        .map(|(i, img)| llm::ImageInput::from_base64(&img.data, &format!("imagem {}", i + 1)))
        .collect::<Result<_>>()?;
    // Anotações: (índice entre as imagens do pedido, descrição).
    let mut notes: Vec<(usize, String)> = Vec::new();
    for (i, img) in req.images.iter().enumerate() {
        if let Some(n) = nonempty(&img.note) {
            if n.chars().count() > prompt::MAX_ANNOTATION_CHARS {
                bail!("a descrição das anotações da imagem {} é longa demais", i + 1);
            }
            notes.push((i, n));
        }
    }
    // `shift`: imagens inseridas antes das do usuário (vistas renderizadas do modelo importado).
    let annotations = |shift: usize| -> Option<String> {
        let list: Vec<(usize, &str)> = notes.iter().map(|(i, n)| (i + 1 + shift, n.as_str())).collect();
        prompt::annotation_context(&list)
    };

    let ai = |first_message: String, images: Vec<llm::ImageInput>, current: Option<&Scene>, opts: &BuildOptions| -> Result<(Scene, Built)> {
        let provider = llm::build_provider(&cfg.ai)?;
        let sources = current.map(|s| s.sources.clone()).unwrap_or_default();
        let run = AiRun {
            provider: provider.as_ref(),
            system: prompt::system_prompt(&cfg.output.printer_name, cfg.output.printer, !sources.is_empty()),
            first_message,
            images,
            attempts: cfg.ai.attempts,
            verbose: false,
            log: &log,
            progress: &progress,
            sources,
        };
        pipeline::generate(&run, opts)
    };
    // Edição por IA de uma cena (com ou sem malhas importadas).
    let edit = |current: &Scene, instruction: &str, opts: &BuildOptions| -> Result<(Scene, Built)> {
        let mut imgs = images.clone();
        let mut context = if current.uses_meshes() {
            if imgs.len() >= llm::MAX_IMAGES {
                bail!("ao editar um modelo importado, anexe no máximo {} imagens", llm::MAX_IMAGES - 1);
            }
            log("→ renderizando vistas do modelo atual para a IA");
            let (text, views) = pipeline::mesh_context(current, opts)?;
            imgs.insert(0, views);
            Some(text)
        } else {
            None
        };
        if let Some(a) = annotations(usize::from(current.uses_meshes())) {
            log(&format!("→ {} vista(s) anotada(s) enviada(s) à IA", notes.len()));
            context = Some(match context {
                Some(c) => format!("{c}\n{a}"),
                None => a,
            });
        }
        let json = serde_json::to_string_pretty(&current.for_ai())?;
        ai(prompt::edit_message(&json, instruction, context.as_deref()), imgs, Some(current), opts)
    };

    // (cena opcional, malha, nome do modelo, descrição/pedido)
    let (scene, built, name, description): (Option<Scene>, Built, String, String) = match req.mode.as_str() {
        "generate" => {
            let (first, desc) = match nonempty(&req.prompt) {
                Some(p) => (p.clone(), p),
                None if !images.is_empty() => (prompt::IMAGE_ONLY_REQUEST.to_string(), "modelo a partir de imagem".to_string()),
                None => bail!("descreva o objeto ou anexe uma imagem"),
            };
            let first = match annotations(0) {
                Some(a) => format!("{first}\n\n{a}"),
                None => first,
            };
            let (s, b) = ai(first, images.clone(), None, &opts)?;
            (Some(s.clone()), b, s.name, desc)
        }
        "edit" => {
            let Some(instruction) = nonempty(&req.instruction) else { bail!("descreva a alteração") };
            let current: Scene = serde_json::from_value(req.scene.context("nenhuma cena carregada para editar")?)
                .context("cena atual inválida")?;
            pipeline::load_sources(&current, sources_base, &mut opts)?;
            let (s, b) = edit(&current, &instruction, &opts)?;
            (Some(s.clone()), b, s.name, instruction)
        }
        "import" => {
            let source = nonempty(&req.source).context("nenhum arquivo enviado")?;
            let display = nonempty(&req.source_name).unwrap_or_else(|| source.clone());
            log(&format!("→ lendo \"{display}\""));
            if source.contains(['/', '\\']) || source.starts_with('.') {
                bail!("nome de arquivo inválido");
            }
            let path = import_dir.join(&source);
            if !path.is_file() {
                bail!("arquivo enviado não encontrado; envie-o novamente");
            }
            let ib = pipeline::build_import(&path, &display, &source, &mut opts)?;
            let r = &ib.built.report;
            log(&format!("  {:.1} × {:.1} × {:.1} mm, {} triângulos", r.size.x, r.size.y, r.size.z, r.triangles));
            match nonempty(&req.instruction) {
                Some(instruction) => {
                    for w in &ib.built.warnings {
                        log(&format!("  ⚠ {w}"));
                    }
                    let (s, b) = edit(&ib.scene, &instruction, &opts)?;
                    (Some(s.clone()), b, s.name, instruction)
                }
                None => {
                    let d = ib.scene.description.clone();
                    (Some(ib.scene.clone()), ib.built, ib.scene.name, d)
                }
            }
        }
        "render" => {
            let s: Scene = serde_json::from_value(req.scene.context("envie uma cena")?).context("cena inválida")?;
            pipeline::load_sources(&s, sources_base, &mut opts)?;
            log(&format!("→ renderizando cena '{}'", s.name));
            let b = pipeline::build(&s, &opts).map_err(|errs| anyhow!("cena inválida:\n  - {}", errs.join("\n  - ")))?;
            let d = if s.description.is_empty() { s.name.clone() } else { s.description.clone() };
            (Some(s.clone()), b, s.name, d)
        }
        "image" => {
            let [img] = images.as_slice() else { bail!("anexe exatamente uma imagem para este modo") };
            let mode = match req.image_mode.as_deref() {
                Some("silhouette") => pipeline::ImageMode::Silhouette(req.silhouette.clone().unwrap_or_default()),
                Some("relief") => pipeline::ImageMode::Relief(req.relief.clone().unwrap_or_default()),
                other => bail!("modo de imagem desconhecido: {other:?}"),
            };
            let file_name = nonempty(&req.image_name)
                .map(|n| n.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or(n))
                .unwrap_or_else(|| "imagem".into());
            log(&format!("→ processando a imagem \"{file_name}\" ({})", match mode {
                pipeline::ImageMode::Silhouette(_) => "silhueta",
                pipeline::ImageMode::Relief(_) => "relevo/litofania",
            }));
            let decoded = crate::imaging::decode(&img.bytes())?;
            let ib = pipeline::build_from_image(&decoded, &file_name, &mode, &opts)?;
            (ib.scene, ib.built, ib.name, ib.description)
        }
        other => bail!("modo desconhecido '{other}'"),
    };

    // Salva 3MF, STL e cena no diretório de saída.
    let p3mf = output::unique_path(&st.out_dir, &name, "3mf");
    let stem = p3mf.file_stem().and_then(|s| s.to_str()).unwrap_or("modelo").to_string();
    let pstl = st.out_dir.join(format!("{stem}.stl"));
    let pscene = output::scene_path_for(&p3mf);
    let meta = ExportMeta { title: &name, description: &description };
    export::write(&p3mf, Format::ThreeMf, &built.mesh, &meta)?;
    export::write(&pstl, Format::Stl, &built.mesh, &meta)?;
    if let Some(s) = &scene {
        std::fs::write(&pscene, serde_json::to_string_pretty(s)? + "\n")?;
    }
    log(&format!("✓ salvo em {}", p3mf.display()));

    let file_url = |p: &Path| format!("/files/{}", p.file_name().and_then(|n| n.to_str()).unwrap_or_default());
    let round = |v: f64| (v * 1e4).round() / 1e4;
    let positions: Vec<f64> = built.mesh.vertices.iter().flat_map(|v| [round(v.x), round(v.y), round(v.z)]).collect();
    let indices: Vec<u32> = built.mesh.triangles.iter().flatten().copied().collect();
    let r = &built.report;
    Ok(json!({
        "name": name,
        "description": scene.as_ref().map(|s| s.description.clone()).filter(|d| !d.is_empty()).unwrap_or_else(|| description.clone()),
        "prompt": description,
        "scene": scene,
        "imported": scene.as_ref().is_some_and(|s| s.uses_meshes()),
        "printer": {"name": cfg.output.printer_name, "size": cfg.output.printer},
        "report": {
            "size": [r.size.x, r.size.y, r.size.z],
            "volume_mm3": r.volume,
            "triangles": r.triangles,
            "vertices": r.vertices,
            "open_edges": r.open_edges,
        },
        "warnings": built.warnings,
        // Posição na mesa = posição na cena + offset (mm); a interface usa para converter as anotações.
        "offset": [built.offset.x, built.offset.y, built.offset.z],
        "mesh": {"positions": positions, "indices": indices},
        "files": {"3mf": file_url(&p3mf), "stl": file_url(&pstl), "scene": scene.as_ref().map(|_| file_url(&pscene))},
        "path": p3mf.display().to_string(),
    }))
}
