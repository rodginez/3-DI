//! Laço de geração: IA → cena → validação → malha → checagens, com autocorreção.

use crate::geometry::mesh::{Mesh, MeshReport};
use crate::geometry::Vec3;
use crate::llm::{extract_json, AiError, CompletionRequest, Message, ModelProvider, Role};
use crate::prompt;
use crate::scene::{self, MeshLib, Scene};
use anyhow::{anyhow, bail, Context};
use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

pub struct BuildOptions {
    pub segments: usize,
    pub printer: [f64; 3],
    pub center: bool,
    /// Malhas importadas usadas pelos nós "mesh".
    pub meshes: MeshLib,
    /// Modelo maior que a mesa vira aviso em vez de erro (importação).
    pub allow_oversize: bool,
}

impl BuildOptions {
    pub fn new(segments: usize, printer: [f64; 3], center: bool) -> Self {
        BuildOptions { segments, printer, center, meshes: MeshLib::new(), allow_oversize: false }
    }
}

pub struct Built {
    pub mesh: Mesh,
    pub report: MeshReport,
    pub warnings: Vec<String>,
    /// Translação aplicada para pôr o modelo na mesa: posição na mesa = posição na cena + offset (mm).
    pub offset: Vec3,
}

/// Não foi possível obter uma cena válida após todas as tentativas.
#[derive(Debug)]
pub struct SceneError(pub String);

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for SceneError {}

/// Converte uma cena em malha posicionada na mesa. Os erros retornados são escritos
/// para serem devolvidos à IA (em inglês).
pub fn build(scene: &Scene, opts: &BuildOptions) -> Result<Built, Vec<String>> {
    let validation = scene.validate();
    if !validation.errors.is_empty() {
        return Err(validation.errors);
    }
    let warnings = validation.warnings;
    let solid = scene.evaluate(opts.segments, &opts.meshes).map_err(|e| vec![e])?;
    if solid.is_empty() {
        return Err(vec![format!(
            "the root node '{}' evaluates to an empty solid (cutters remove everything, or intersection children do not overlap)",
            scene.root
        )]);
    }
    let mesh = Mesh::from_solid(&solid);
    place_and_check(mesh, opts, warnings)
}

/// Posiciona a malha na mesa e verifica volume, tamanho e qualidade.
pub fn place_and_check(mut mesh: Mesh, opts: &BuildOptions, mut warnings: Vec<String>) -> Result<Built, Vec<String>> {
    mesh.compact();
    if mesh.triangles.is_empty() {
        return Err(vec!["the resulting mesh has no triangles".into()]);
    }

    // Posiciona: menor Z em 0 e, opcionalmente, centro XY no centro da mesa.
    let b = mesh.bounds();
    let mut d = Vec3::new(0.0, 0.0, -b.min.z);
    if opts.center {
        let c = b.center();
        d.x = opts.printer[0] / 2.0 - c.x;
        d.y = opts.printer[1] / 2.0 - c.y;
    }
    mesh.translate(d);

    let report = mesh.report();
    let s = report.size;
    let p = opts.printer;
    let mut errors = Vec::new();
    if report.volume <= 1e-6 {
        errors.push(format!(
            "the resulting solid has non-positive volume ({:.3} mm³); check that faces are not inverted and parts are not degenerate",
            report.volume
        ));
    }
    if s.x > p[0] + 1e-6 || s.y > p[1] + 1e-6 || s.z > p[2] + 1e-6 {
        if opts.allow_oversize {
            warnings.push(format!(
                "o modelo mede {:.1} × {:.1} × {:.1} mm e não cabe na mesa ({} × {} × {} mm); peça para reduzi-lo",
                s.x, s.y, s.z, p[0], p[1], p[2]
            ));
        } else {
        errors.push(format!(
            "the model measures {:.1} x {:.1} x {:.1} mm and does not fit the build volume {} x {} x {} mm; scale it down or rearrange parts",
            s.x, s.y, s.z, p[0], p[1], p[2]
        ));
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    if !opts.center {
        let nb = mesh.bounds();
        if nb.min.x < 0.0 || nb.min.y < 0.0 || nb.max.x > p[0] || nb.max.y > p[1] {
            warnings.push("model extends beyond the plate area (use centering or move it in Bambu Studio)".into());
        }
    }
    let min_dim = s.x.min(s.y).min(s.z);
    if min_dim < 0.8 {
        warnings.push(format!("the thinnest overall dimension is {min_dim:.2} mm (< 0.8 mm); it may not print well"));
    } else if s.x.max(s.y).max(s.z) < 2.0 {
        warnings.push("the model is very small (< 2 mm)".into());
    }
    if report.open_edges > 0 {
        warnings.push(format!(
            "the mesh has {} open edges; Bambu Studio usually repairs this automatically",
            report.open_edges
        ));
    }
    Ok(Built { mesh, report, warnings, offset: d })
}

/// Modo de derivação direta da imagem (sem IA).
#[derive(Clone, Debug)]
pub enum ImageMode {
    Silhouette(crate::imaging::SilhouetteOptions),
    Relief(crate::imaging::ReliefOptions),
}

/// Resultado de um modelo derivado de imagem. Relevos não têm cena (só malha).
pub struct ImageBuild {
    pub scene: Option<Scene>,
    pub built: Built,
    pub name: String,
    pub description: String,
}

pub fn build_from_image(
    img: &image::DynamicImage,
    file_name: &str,
    mode: &ImageMode,
    opts: &BuildOptions,
) -> anyhow::Result<ImageBuild> {
    let fail = |errs: Vec<String>| anyhow::Error::new(SceneError(format!("não foi possível gerar o modelo:\n  - {}", errs.join("\n  - "))));
    match mode {
        ImageMode::Silhouette(o) => {
            let (scene, mut warnings) = crate::imaging::silhouette_scene(img, file_name, o)?;
            let mut built = build(&scene, opts).map_err(fail)?;
            warnings.append(&mut built.warnings);
            built.warnings = warnings;
            Ok(ImageBuild { name: scene.name.clone(), description: scene.description.clone(), scene: Some(scene), built })
        }
        ImageMode::Relief(o) => {
            let (mesh, name, description, warnings) = crate::imaging::relief_mesh(img, file_name, o)?;
            let built = place_and_check(mesh, opts, warnings).map_err(fail)?;
            Ok(ImageBuild { scene: None, built, name, description })
        }
    }
}

// ---------------------------------------------------------------- modelos importados

/// Onde procurar os arquivos de `Scene::sources`.
#[derive(Clone, Copy)]
pub enum SourceBase<'a> {
    /// Linha de comando: caminhos absolutos ou relativos a este diretório.
    Dir(&'a Path),
    /// Interface: apenas nomes de arquivo dentro deste diretório.
    Restricted(&'a Path),
}

fn resolve_source(src: &str, base: SourceBase) -> anyhow::Result<PathBuf> {
    match base {
        SourceBase::Dir(dir) => {
            let p = Path::new(src);
            Ok(if p.is_absolute() { p.to_path_buf() } else { dir.join(p) })
        }
        SourceBase::Restricted(dir) => {
            let p = Path::new(src);
            let simple = p.components().count() == 1 && matches!(p.components().next(), Some(Component::Normal(_)));
            if !simple || src.starts_with('.') {
                bail!("origem de malha inválida: {src:?}");
            }
            Ok(dir.join(p))
        }
    }
}

/// Centraliza a malha em X/Y na origem e apoia a base em z = 0.
pub fn normalize(mesh: &mut Mesh) {
    let b = mesh.bounds();
    let c = b.center();
    mesh.translate(Vec3::new(-c.x, -c.y, -b.min.z));
}

/// Carrega as malhas usadas pela cena (normalizadas) para `opts.meshes`.
pub fn load_sources(scene: &Scene, base: SourceBase, opts: &mut BuildOptions) -> anyhow::Result<()> {
    for (name, src) in &scene.sources {
        if opts.meshes.contains_key(name) {
            continue;
        }
        let path = resolve_source(src, base)?;
        let imported = crate::import::load_path(&path).with_context(|| format!("carregando a malha '{name}'"))?;
        let mut mesh = imported.mesh;
        normalize(&mut mesh);
        opts.meshes.insert(name.clone(), mesh.to_solid());
    }
    Ok(())
}

/// Modelo importado pronto para visualizar/editar.
pub struct ImportBuild {
    pub scene: Scene,
    pub built: Built,
}

/// Lê um STL/3MF e monta a cena inicial (um nó "mesh"). `source` é o valor gravado
/// em `Scene::sources` (caminho do arquivo, ou nome dentro da pasta de importados).
pub fn build_import(path: &Path, display_name: &str, source: &str, opts: &mut BuildOptions) -> anyhow::Result<ImportBuild> {
    let imported = crate::import::load_path(path)?;
    let mut mesh = imported.mesh;
    normalize(&mut mesh);
    let r = mesh.report();
    let stem = display_name.rsplit_once('.').map(|(s, _)| s).unwrap_or(display_name);
    let description = format!(
        "Importado de \"{display_name}\": {:.1} × {:.1} × {:.1} mm, {} triângulos{}.",
        r.size.x,
        r.size.y,
        r.size.z,
        r.triangles,
        if imported.objects > 1 { format!(", {} objetos", imported.objects) } else { String::new() }
    );
    let scene = Scene::from_import(&crate::output::sanitize(stem), &description, source);
    let mut warnings = imported.warnings;
    if r.open_edges > 0 {
        warnings.push(format!(
            "a malha original não é fechada ({} arestas abertas); edições com furos/cortes podem falhar ou sair imperfeitas",
            r.open_edges
        ));
    }
    if r.triangles > 150_000 {
        warnings.push(format!("modelo com {} triângulos: edições podem demorar alguns minutos", r.triangles));
    }
    opts.meshes.insert("original".into(), mesh.to_solid());
    let saved = opts.allow_oversize;
    opts.allow_oversize = true;
    let result = build(&scene, opts);
    opts.allow_oversize = saved;
    let mut built = result.map_err(|e| anyhow!("não foi possível montar o modelo importado: {}", e.join("; ")))?;
    warnings.append(&mut built.warnings);
    built.warnings = warnings;
    Ok(ImportBuild { scene, built })
}

/// Contexto para a IA editar cenas com malhas importadas: descrição textual (medidas)
/// e uma imagem com vistas do modelo atual.
pub fn mesh_context(scene: &Scene, opts: &BuildOptions) -> anyhow::Result<(String, crate::llm::ImageInput)> {
    let mut text = String::from("Imported meshes available to the \"mesh\" op (as placed by a mesh node without transforms):\n");
    for name in scene.sources.keys() {
        let solid = opts.meshes.get(name).ok_or_else(|| anyhow!("malha '{name}' não carregada"))?;
        let b = solid.bounds();
        let s = b.size();
        text.push_str(&format!(
            "- \"{name}\": {:.1} x {:.1} x {:.1} mm; spans x {:.1}..{:.1}, y {:.1}..{:.1}, z {:.1}..{:.1}\n",
            s.x, s.y, s.z, b.min.x, b.max.x, b.min.y, b.max.y, b.min.z, b.max.z
        ));
    }
    let solid = scene.evaluate(opts.segments, &opts.meshes).map_err(|e| anyhow!(e))?;
    let mesh = Mesh::from_solid(&solid);
    let b = mesh.bounds();
    text.push_str(&format!(
        "The current model (whole scene, before the program places it on the bed) spans x {:.1}..{:.1}, y {:.1}..{:.1}, z {:.1}..{:.1} mm.\n",
        b.min.x, b.max.x, b.min.y, b.max.y, b.min.z, b.max.z
    ));
    let (png, step) = crate::render::views_png(&mesh)?;
    text.push_str(&crate::render::legend(step));
    let image = crate::llm::ImageInput::from_bytes(&png, "vistas do modelo")?;
    Ok((text, image))
}

pub struct AiRun<'a> {
    pub provider: &'a dyn ModelProvider,
    pub system: String,
    pub first_message: String,
    /// Imagens de referência anexadas à primeira mensagem.
    pub images: Vec<crate::llm::ImageInput>,
    pub attempts: u32,
    pub verbose: bool,
    /// Recebe linhas de log (tentativas, erros de validação, uso de tokens).
    pub log: &'a dyn Fn(&str),
    /// Recebe (caracteres gerados, segundos decorridos) durante o streaming.
    pub progress: &'a dyn Fn(usize, f64),
    /// Malhas importadas da cena em edição (preservadas na cena resultante).
    pub sources: BTreeMap<String, String>,
}

/// Log e progresso padrão para a linha de comando (stderr).
pub fn stderr_log(line: &str) {
    eprintln!("{line}");
}

pub fn stderr_progress(chars: usize, secs: f64) {
    eprint!("\r  gerando… {chars} caracteres ({secs:.0}s)   ");
    let _ = std::io::stderr().flush();
}

/// Executa o laço IA → cena → malha, devolvendo os erros à IA até `attempts` vezes.
pub fn generate(run: &AiRun, opts: &BuildOptions) -> anyhow::Result<(Scene, Built)> {
    let schema = scene::json_schema(!run.sources.is_empty());
    let mut messages = vec![Message { role: Role::User, content: run.first_message.clone(), images: run.images.clone() }];
    if !run.images.is_empty() {
        (run.log)(&format!("  {} imagem(ns) de referência anexada(s)", run.images.len()));
    }
    let mut last_problems = Vec::new();
    let (mut total_in, mut total_out) = (0u64, 0u64);

    for attempt in 1..=run.attempts {
        (run.log)(&format!("→ tentativa {attempt}/{} com {}", run.attempts, run.provider.describe()));
        let started = Instant::now();
        let mut progress = |n: usize| (run.progress)(n, started.elapsed().as_secs_f64());
        let req = CompletionRequest { system: &run.system, messages: &messages, schema: Some(&schema) };
        let completion = run.provider.complete(&req, &mut progress).map_err(|e: AiError| anyhow::Error::new(e))?;
        (run.log)(&format!(
            "  resposta recebida em {:.0}s ({} tokens de entrada, {} de saída){}",
            started.elapsed().as_secs_f64(),
            completion.input_tokens,
            completion.output_tokens,
            if completion.model.is_empty() { String::new() } else { format!(" — {}", completion.model) }
        ));
        total_in += completion.input_tokens;
        total_out += completion.output_tokens;
        for n in &completion.notes {
            (run.log)(&format!("  ℹ {n}"));
        }
        if run.verbose {
            (run.log)(&format!("--- resposta ---\n{}\n----------------", completion.text));
        }

        let problems = match serde_json::from_str::<Scene>(extract_json(&completion.text)) {
            Err(e) => vec![format!("the reply is not a valid scene JSON object: {e}")],
            Ok(mut scene) => {
                scene.sources = run.sources.clone();
                match build(&scene, opts) {
                    Ok(built) => {
                        if attempt > 1 {
                            (run.log)(&format!("  ✓ cena corrigida na tentativa {attempt}"));
                        }
                        if attempt > 1 || run.verbose {
                            (run.log)(&format!("  tokens totais: {total_in} entrada, {total_out} saída"));
                        }
                        return Ok((scene, built));
                    }
                    Err(p) => p,
                }
            }
        };
        (run.log)("  ✗ cena inválida:");
        for p in &problems {
            (run.log)(&format!("    - {p}"));
        }
        messages.push(Message::assistant(completion.text));
        messages.push(Message::user(prompt::correction_message(&problems)));
        last_problems = problems;
    }
    Err(anyhow::Error::new(SceneError(format!(
        "não foi possível obter uma cena válida após {} tentativa(s). Últimos problemas:\n  - {}",
        run.attempts,
        last_problems.join("\n  - ")
    ))))
}
