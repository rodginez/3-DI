//! prompt3d — gera modelos 3D imprimíveis (3MF/STL para Bambu Studio) a partir de prompts.

mod config;
mod export;
mod geometry;
mod imaging;
mod import;
mod llm;
mod output;
mod pipeline;
mod prompt;
mod render;
mod scene;
mod ui;

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use config::{Config, Overrides};
use export::{ExportMeta, Format};
use pipeline::{AiRun, BuildOptions, Built};
use scene::Scene;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "prompt3d", version, about = "Gera modelos 3D para impressão (3MF/STL, compatíveis com Bambu Studio) a partir de texto, usando IA")]
struct Cli {
    /// Arquivo de configuração (padrão: ./prompt3d.toml ou ~/.config/prompt3d/config.toml)
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Sem subcomando, abre a interface gráfica.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Gera um modelo a partir de uma descrição em texto
    Generate {
        /// Descrição do objeto (ex.: "suporte de parede para fone, 2 parafusos M4"); opcional com --image
        prompt: Option<String>,
        /// Imagem de referência: foto, esboço ou desenho técnico (PNG, JPEG, GIF, WEBP). Pode repetir até 4x.
        #[arg(short, long = "image", value_name = "ARQUIVO")]
        images: Vec<PathBuf>,
        #[command(flatten)]
        ai: AiArgs,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Altera um modelo com uma instrução em texto: cena (.scene.json) ou arquivo STL/3MF
    Edit {
        /// Cena gerada anteriormente (.scene.json) ou modelo existente (.stl, .3mf)
        scene: PathBuf,
        /// O que mudar (ex.: "aumente os furos para M5 e arredonde a base")
        instruction: String,
        /// Imagem de referência para a alteração. Pode repetir até 4x.
        #[arg(short, long = "image", value_name = "ARQUIVO")]
        images: Vec<PathBuf>,
        #[command(flatten)]
        ai: AiArgs,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Converte uma cena (.scene.json) ou um STL/3MF em 3MF/STL, sem usar IA
    Render {
        /// Cena (.scene.json) ou modelo (.stl, .3mf)
        scene: PathBuf,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Gera um modelo direto dos pixels de uma imagem, sem IA: silhueta extrudada, litofania ou relevo
    FromImage {
        /// Imagem (PNG, JPEG, GIF, WEBP). Para silhueta: logo/desenho escuro em fundo claro ou PNG com transparência.
        image: PathBuf,
        /// silhueta | litofania | relevo
        #[arg(short, long, default_value = "silhueta")]
        mode: String,
        /// Maior dimensão da peça em mm (padrão: 60 na silhueta, 100 no relevo/litofania)
        #[arg(long)]
        size: Option<f64>,
        /// Silhueta: espessura da extrusão em mm (padrão 4)
        #[arg(long)]
        thickness: Option<f64>,
        /// Silhueta: limiar de claro/escuro 0–255 (padrão: automático)
        #[arg(long)]
        threshold: Option<f64>,
        /// Inverte cheio/vazio (silhueta) ou claro/escuro (relevo/litofania)
        #[arg(long)]
        invert: bool,
        /// Relevo/litofania: espessura mínima em mm (padrão 0,8)
        #[arg(long)]
        min: Option<f64>,
        /// Relevo/litofania: espessura máxima em mm (padrão 3)
        #[arg(long)]
        max: Option<f64>,
        /// Relevo/litofania: largura da moldura em mm (padrão 3; 0 = sem moldura)
        #[arg(long)]
        border: Option<f64>,
        /// Relevo/litofania: tamanho do pixel em mm (padrão 0,3)
        #[arg(long)]
        resolution: Option<f64>,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Mostra medidas e informações de um modelo (.stl, .3mf ou .scene.json)
    Info {
        file: PathBuf,
        /// Salva uma imagem PNG com vistas do modelo (as mesmas enviadas à IA ao editar)
        #[arg(long, value_name = "PNG")]
        views: Option<PathBuf>,
        /// Perfil de impressora para checar se o modelo cabe na mesa
        #[arg(long)]
        printer: Option<String>,
    },
    /// Gerencia a configuração
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Abre a interface gráfica com preview 3D no navegador
    Ui {
        /// Porta local
        #[arg(long, default_value_t = 7878)]
        port: u16,
        /// Diretório onde os modelos gerados são salvos (padrão: Documentos/prompt3d)
        #[arg(long)]
        out_dir: Option<PathBuf>,
        /// Não abrir o navegador automaticamente
        #[arg(long)]
        no_open: bool,
    },
    /// Imprime o JSON Schema da linguagem de cena
    Schema,
}

#[derive(Subcommand)]
enum ConfigAction {
    /// Cria o arquivo de configuração padrão em ~/.config/prompt3d/config.toml
    Init {
        /// Sobrescreve se já existir
        #[arg(long)]
        force: bool,
    },
    /// Mostra a configuração efetiva
    Show,
}

#[derive(Args, Clone, Default)]
struct AiArgs {
    /// Provedor de IA: anthropic | openai (qualquer API compatível com OpenAI)
    #[arg(long)]
    provider: Option<String>,
    /// ID do modelo (padrão: claude-sonnet-5-5)
    #[arg(long)]
    model: Option<String>,
    /// Endpoint da API (ex.: http://localhost:11434/v1 para Ollama)
    #[arg(long)]
    base_url: Option<String>,
    /// Esforço de raciocínio (Anthropic): low | medium | high | xhigh | max
    #[arg(long)]
    effort: Option<String>,
    /// Limite de tokens de saída
    #[arg(long)]
    max_tokens: Option<u32>,
    /// Tentativas de geração + autocorreção
    #[arg(long)]
    attempts: Option<u32>,
    /// Mostra respostas da IA e detalhes
    #[arg(short, long)]
    verbose: bool,
}

#[derive(Args, Clone, Default)]
struct OutArgs {
    /// Arquivo de saída (padrão: <nome-do-modelo>.3mf)
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Formato: 3mf | stl (padrão: 3mf, ou inferido pela extensão de --output)
    #[arg(short, long)]
    format: Option<String>,
    /// Perfil de impressora: x1c, x1e, p1s, p1p, p2s, a1, a1mini, h2d ou personalizado
    #[arg(long)]
    printer: Option<String>,
    /// Segmentos por volta em superfícies curvas
    #[arg(long)]
    segments: Option<usize>,
    /// Onde salvar a cena gerada (padrão: <saída>.scene.json)
    #[arg(long)]
    save_scene: Option<PathBuf>,
    /// Não salvar a cena
    #[arg(long)]
    no_save_scene: bool,
    /// Não centralizar o modelo na mesa
    #[arg(long)]
    no_center: bool,
}

fn overrides(cli_config: &Option<PathBuf>, ai: Option<&AiArgs>, out: Option<&OutArgs>) -> Overrides {
    let mut o = Overrides { config_path: cli_config.clone(), ..Default::default() };
    if let Some(a) = ai {
        o.provider = a.provider.clone();
        o.model = a.model.clone();
        o.base_url = a.base_url.clone();
        o.effort = a.effort.clone();
        o.max_tokens = a.max_tokens;
        o.attempts = a.attempts;
    }
    if let Some(out) = out {
        o.format = out
            .format
            .clone()
            .or_else(|| out.output.as_ref().and_then(|p| p.extension()).and_then(|e| e.to_str()).filter(|e| Format::parse(e).is_some()).map(str::to_string));
        o.segments = out.segments;
        o.no_center = out.no_center;
        o.printer = out.printer.clone();
    }
    o
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // Aberto com duplo clique (sem argumentos): em caso de erro, espera o usuário ler.
    let interactive = cli.command.is_none();
    // O CSG por BSP é recursivo; uma pilha grande evita estouro em modelos complexos.
    let handle = std::thread::Builder::new().stack_size(512 * 1024 * 1024).spawn(move || run(cli));
    let result = match handle.map(|h| h.join()) {
        Ok(Ok(r)) => r,
        Ok(Err(_)) => return ExitCode::from(1),
        Err(e) => Err(anyhow::anyhow!("falha ao iniciar: {e}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("erro: {e:#}");
            if interactive {
                eprintln!("\nPressione Enter para fechar.");
                let _ = std::io::stdin().read_line(&mut String::new());
            }
            if e.downcast_ref::<llm::AiError>().is_some() {
                ExitCode::from(2)
            } else if e.downcast_ref::<pipeline::SceneError>().is_some() {
                ExitCode::from(3)
            } else {
                ExitCode::from(1)
            }
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    let command = cli.command.unwrap_or(Command::Ui { port: 7878, out_dir: None, no_open: false });
    match &command {
        Command::Generate { prompt, images, ai, out } => {
            let cfg = config::load(&overrides(&cli.config, Some(ai), Some(out)))?;
            let images = load_images(images)?;
            let text = prompt.as_deref().map(str::trim).filter(|p| !p.is_empty());
            let first = match (text, images.is_empty()) {
                (Some(t), _) => t.to_string(),
                (None, false) => prompt::IMAGE_ONLY_REQUEST.to_string(),
                (None, true) => bail!("informe a descrição do objeto e/ou uma imagem com --image"),
            };
            let description = text.unwrap_or("modelo a partir de imagem").to_string();
            ai_command(&cfg, ai, out, first, images, &description, build_options(&cfg), Default::default())
        }
        Command::Edit { scene, instruction, images, ai, out } => {
            let cfg = config::load(&overrides(&cli.config, Some(ai), Some(out)))?;
            let mut opts = build_options(&cfg);
            let current = open_model(scene, &mut opts)?.0;
            let mut images = load_images(images)?;
            let context = if current.uses_meshes() {
                if images.len() >= llm::MAX_IMAGES {
                    bail!("ao editar um modelo importado, anexe no máximo {} imagens", llm::MAX_IMAGES - 1);
                }
                eprintln!("→ renderizando vistas do modelo atual para a IA");
                let (text, views) = pipeline::mesh_context(&current, &opts)?;
                images.insert(0, views);
                Some(text)
            } else {
                None
            };
            let json = serde_json::to_string_pretty(&current.for_ai())?;
            let first = prompt::edit_message(&json, instruction, context.as_deref());
            ai_command(&cfg, ai, out, first, images, instruction, opts, current.sources.clone())
        }
        Command::Render { scene, out } => {
            let cfg = config::load(&overrides(&cli.config, None, Some(out)))?;
            let mut opts = build_options(&cfg);
            let (s, imported) = open_model(scene, &mut opts)?;
            let built = match imported {
                Some(b) => b,
                None => pipeline::build(&s, &opts).map_err(|errs| {
                    anyhow::Error::new(pipeline::SceneError(format!("cena inválida:\n  - {}", errs.join("\n  - "))))
                })?,
            };
            let description = if s.description.is_empty() { s.name.clone() } else { s.description.clone() };
            finish(&cfg, out, &s.name, Some(&s), &built, &description, false)
        }
        Command::Info { file, views, printer } => {
            let ov = Overrides { config_path: cli.config.clone(), printer: printer.clone(), ..Default::default() };
            let cfg = config::load(&ov)?;
            let mut opts = build_options(&cfg);
            opts.allow_oversize = true;
            let (s, imported) = open_model(file, &mut opts)?;
            let built = match imported {
                Some(b) => b,
                None => pipeline::build(&s, &opts).map_err(|errs| anyhow::anyhow!("cena inválida:\n  - {}", errs.join("\n  - ")))?,
            };
            let r = &built.report;
            println!("{}", file.display());
            if !s.description.is_empty() {
                println!("  {}", s.description);
            }
            println!("  dimensões:   {:.2} × {:.2} × {:.2} mm (X × Y × Z)", r.size.x, r.size.y, r.size.z);
            println!("  volume:      {:.2} cm³", r.volume / 1000.0);
            println!("  triângulos:  {} ({} vértices)", r.triangles, r.vertices);
            println!(
                "  malha:       {}",
                if r.open_edges == 0 { "fechada (watertight)".to_string() } else { format!("{} arestas abertas", r.open_edges) }
            );
            let p = cfg.output.printer;
            let fits = r.size.x <= p[0] && r.size.y <= p[1] && r.size.z <= p[2];
            println!("  impressora:  {} ({} × {} × {} mm) — {}", cfg.output.printer_name, p[0], p[1], p[2], if fits { "cabe na mesa" } else { "NÃO cabe na mesa" });
            for w in built.warnings.iter().filter(|w| !w.contains("não cabe na mesa")) {
                println!("  ⚠ {w}");
            }
            if let Some(png_path) = views {
                let mut mesh = built.mesh.clone();
                pipeline::normalize(&mut mesh);
                let (png, _) = render::views_png(&mesh)?;
                std::fs::write(png_path, png).with_context(|| format!("gravando {}", png_path.display()))?;
                println!("  vistas salvas em {}", png_path.display());
            }
            Ok(())
        }
        Command::FromImage { image, mode, size, thickness, threshold, invert, min, max, border, resolution, out } => {
            let cfg = config::load(&overrides(&cli.config, None, Some(out)))?;
            let mode = match mode.to_lowercase().as_str() {
                "silhueta" | "silhouette" => {
                    let d = imaging::SilhouetteOptions::default();
                    pipeline::ImageMode::Silhouette(imaging::SilhouetteOptions {
                        size: size.unwrap_or(d.size),
                        thickness: thickness.unwrap_or(d.thickness),
                        threshold: *threshold,
                        invert: *invert,
                    })
                }
                m @ ("litofania" | "lithophane" | "relevo" | "relief") => {
                    let d = imaging::ReliefOptions::default();
                    pipeline::ImageMode::Relief(imaging::ReliefOptions {
                        kind: if m.starts_with('l') { imaging::ReliefKind::Lithophane } else { imaging::ReliefKind::Relief },
                        size: size.unwrap_or(d.size),
                        min: min.unwrap_or(d.min),
                        max: max.unwrap_or(d.max),
                        border: border.unwrap_or(d.border),
                        resolution: resolution.unwrap_or(d.resolution),
                        invert: *invert,
                    })
                }
                other => bail!("modo desconhecido '{other}' (use silhueta, litofania ou relevo)"),
            };
            let bytes = std::fs::read(image).with_context(|| format!("lendo {}", image.display()))?;
            let img = imaging::decode(&bytes).with_context(|| image.display().to_string())?;
            let stem = image.file_stem().and_then(|s| s.to_str()).unwrap_or("imagem");
            let ib = pipeline::build_from_image(&img, stem, &mode, &build_options(&cfg))?;
            finish(&cfg, out, &ib.name, ib.scene.as_ref(), &ib.built, &ib.description, true)
        }
        Command::Config { action } => config_command(&cli.config, action),
        Command::Ui { port, out_dir, no_open } => {
            let dir = out_dir.clone().unwrap_or_else(config::default_output_dir);
            ui::serve(cli.config.clone(), *port, dir, !no_open)
        }
        Command::Schema => {
            println!("{}", serde_json::to_string_pretty(&scene::json_schema(false))?);
            Ok(())
        }
    }
}

fn build_options(cfg: &Config) -> BuildOptions {
    BuildOptions::new(cfg.output.segments, cfg.output.printer, cfg.output.center)
}

/// Abre uma cena (.scene.json, carregando as malhas que ela usa) ou um STL/3MF
/// (criando a cena inicial). No segundo caso devolve também o modelo já montado.
fn open_model(path: &Path, opts: &mut BuildOptions) -> Result<(Scene, Option<Built>)> {
    if import::is_model_file(path) {
        let abs = std::path::absolute(path)?;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("modelo");
        let source = abs.to_str().context("caminho do arquivo não é UTF-8")?;
        let ib = pipeline::build_import(&abs, name, source, opts)?;
        return Ok((ib.scene, Some(ib.built)));
    }
    let s = load_scene(path)?;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    pipeline::load_sources(&s, pipeline::SourceBase::Dir(dir), opts)?;
    Ok((s, None))
}

fn load_scene(path: &Path) -> Result<Scene> {
    let text = std::fs::read_to_string(path).with_context(|| format!("lendo {}", path.display()))?;
    serde_json::from_str(llm::extract_json(&text)).with_context(|| format!("cena inválida em {}", path.display()))
}

fn load_images(paths: &[PathBuf]) -> Result<Vec<llm::ImageInput>> {
    if paths.len() > llm::MAX_IMAGES {
        bail!("no máximo {} imagens por pedido", llm::MAX_IMAGES);
    }
    paths.iter().map(|p| llm::ImageInput::from_path(p)).collect()
}

#[allow(clippy::too_many_arguments)]
fn ai_command(
    cfg: &Config,
    ai: &AiArgs,
    out: &OutArgs,
    first_message: String,
    images: Vec<llm::ImageInput>,
    description: &str,
    opts: BuildOptions,
    sources: std::collections::BTreeMap<String, String>,
) -> Result<()> {
    let provider = llm::build_provider(&cfg.ai)?;
    let run = AiRun {
        provider: provider.as_ref(),
        system: prompt::system_prompt(&cfg.output.printer_name, cfg.output.printer, !sources.is_empty()),
        first_message,
        images,
        attempts: cfg.ai.attempts,
        verbose: ai.verbose,
        log: &|l: &str| {
            eprint!("\r");
            pipeline::stderr_log(l)
        },
        progress: &pipeline::stderr_progress,
        sources,
    };
    let (scene, built) = pipeline::generate(&run, &opts)?;
    finish(cfg, out, &scene.name, Some(&scene), &built, description, true)
}

/// Grava o modelo (e a cena, se houver) e imprime o resumo.
fn finish(
    cfg: &Config,
    out: &OutArgs,
    name: &str,
    scene: Option<&Scene>,
    built: &Built,
    description: &str,
    save_scene_default: bool,
) -> Result<()> {
    let format = cfg.output.format;
    let output = out.output.clone().unwrap_or_else(|| output::unique_path(Path::new("."), name, format.extension()));
    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).with_context(|| format!("criando {}", parent.display()))?;
    }
    let meta = ExportMeta { title: name, description };
    export::write(&output, format, &built.mesh, &meta).with_context(|| format!("gravando {}", output.display()))?;

    let scene_out = match scene {
        Some(s) if !out.no_save_scene => {
            let path = out.save_scene.clone().or_else(|| save_scene_default.then(|| output::scene_path_for(&output)));
            if let Some(p) = &path {
                std::fs::write(p, serde_json::to_string_pretty(s)? + "\n").with_context(|| format!("gravando {}", p.display()))?;
            }
            path
        }
        _ => None,
    };

    let r = &built.report;
    let summary = scene.map(|s| s.description.as_str()).filter(|d| !d.is_empty()).unwrap_or(description);
    println!("✓ {} — {}", output.display(), summary);
    println!(
        "  {:.1} × {:.1} × {:.1} mm · volume {:.1} cm³ · {} triângulos / {} vértices · impressora {}",
        r.size.x,
        r.size.y,
        r.size.z,
        r.volume / 1000.0,
        r.triangles,
        r.vertices,
        cfg.output.printer_name
    );
    if let Some(p) = &scene_out {
        println!("  cena salva em {} (use `prompt3d edit` para alterar)", p.display());
    }
    for w in &built.warnings {
        println!("  ⚠ {w}");
    }
    Ok(())
}

fn config_command(path: &Option<PathBuf>, action: &ConfigAction) -> Result<()> {
    match action {
        ConfigAction::Init { force } => {
            let target = match path {
                Some(p) => p.clone(),
                None => config::user_config_path().context("não foi possível determinar o diretório home")?,
            };
            if target.exists() && !force {
                bail!("{} já existe (use --force para sobrescrever)", target.display());
            }
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&target, config::DEFAULT_CONFIG_TOML)?;
            println!("✓ configuração criada em {}", target.display());
            Ok(())
        }
        ConfigAction::Show => {
            let cfg = config::load(&Overrides { config_path: path.clone(), ..Default::default() })?;
            let a = &cfg.ai;
            println!("arquivo:            {}", cfg.source.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "(nenhum — usando padrões)".into()));
            println!("[ai]");
            println!("provider:           {}", a.provider.name());
            println!("model:              {}", a.model);
            println!("base_url:           {}", a.base_url);
            println!(
                "api_key:            {} ({})",
                a.api_key.as_deref().map(config::mask_key).unwrap_or_else(|| "não definida".into()),
                a.api_key_env
            );
            println!("max_tokens:         {}", a.max_tokens);
            println!("timeout_secs:       {}", a.timeout_secs);
            println!("effort:             {}", a.effort.as_deref().unwrap_or("(padrão do modelo)"));
            println!("fallbacks:          {}", a.fallbacks);
            println!("structured_output:  {}", a.structured_output);
            println!("attempts:           {}", a.attempts);
            println!("[output]");
            println!("format:             {}", cfg.output.format.extension());
            println!("segments:           {}", cfg.output.segments);
            println!("center:             {}", cfg.output.center);
            let p = cfg.output.printer;
            println!("printer:            {} ({} × {} × {} mm)", cfg.output.printer_name, p[0], p[1], p[2]);
            Ok(())
        }
    }
}
