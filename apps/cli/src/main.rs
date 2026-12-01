use clap::{Parser, Subcommand};
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;
use transcodepilot_core::{
    probe_capabilities, probe_media, tools as media_tools, ConversionQueueManager, GroupOptions,
    HistoryStore, OutputDestination, PresetRegistry, QualityTier, ToolPaths,
    DEFAULT_MAX_CONCURRENCY,
};

#[derive(Parser)]
#[command(name = "transcodepilot", about = "Local macOS media converter CLI by PilotFoundry")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show detected ffmpeg/ffprobe/rsvg-convert paths and hardware acceleration capabilities
    Doctor,
    /// List available conversion presets
    Presets,
    /// Probe media file streams, duration, dimensions, SVG size, and external subtitles
    Probe { path: PathBuf },
    /// Convert one or more files using a preset
    Convert {
        #[arg(short, long)]
        preset: String,
        #[arg(short, long, default_value = "medium")]
        quality: String,
        #[arg(short, long)]
        out_dir: Option<PathBuf>,
        #[arg(long)]
        stitch: bool,
        #[arg(long)]
        max_width: Option<u32>,
        #[arg(long)]
        max_height: Option<u32>,
        #[arg(long)]
        target_size_mb: Option<f64>,
        #[arg(long, default_value_t = 2.0)]
        svg_scale: f64,
        #[arg(long)]
        white_bg: bool,
        #[arg(long, default_value_t = DEFAULT_MAX_CONCURRENCY)]
        concurrency: usize,
        files: Vec<PathBuf>,
    },
    /// Run a media utility tool
    Tools {
        #[command(subcommand)]
        tool: ToolCmd,
    },
}

#[derive(Subcommand)]
enum ToolCmd {
    Faststart { input: PathBuf, output: PathBuf },
    AudioImage { image: PathBuf, audio: PathBuf, output: PathBuf },
    VideoToImages {
        input: PathBuf,
        out_dir: PathBuf,
        #[arg(default_value_t = 1.0)]
        fps: f32,
        #[arg(default_value = "png")]
        format: String,
    },
    ExportTrack { input: PathBuf, stream: usize, output: PathBuf },
    MultiPreset { input: PathBuf, out_dir: PathBuf, presets: Vec<String> },
    Metadata {
        path: PathBuf,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        artist: Option<String>,
        #[arg(long)]
        album: Option<String>,
    },
}

fn parse_quality(s: &str) -> QualityTier {
    match s.to_ascii_lowercase().as_str() {
        "low" => QualityTier::Low,
        "high" => QualityTier::High,
        "ultra" => QualityTier::Ultra,
        "copy" => QualityTier::Copy,
        "custom" => QualityTier::Custom,
        _ => QualityTier::Medium,
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let tools = ToolPaths::discover(None, None)?;
    let hw = probe_capabilities(&tools);
    let registry = PresetRegistry::load(None)?;

    match cli.cmd {
        Cmd::Doctor => {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "tools": tools,
                    "capabilities": hw,
                }))?
            );
        }
        Cmd::Presets => {
            for p in registry.list() {
                println!(
                    "{:<18} {:<22} .{:<5} {}",
                    p.id, p.name, p.extension, p.description
                );
            }
        }
        Cmd::Probe { path } => {
            let info = probe_media(&tools, &path)?;
            println!("{}", serde_json::to_string_pretty(&info)?);
        }
        Cmd::Convert {
            preset,
            quality,
            out_dir,
            stitch,
            max_width,
            max_height,
            target_size_mb,
            svg_scale,
            white_bg,
            concurrency,
            files,
        } => {
            let mgr = ConversionQueueManager::new(
                tools,
                hw,
                registry,
                HistoryStore::new(None),
                concurrency,
            );
            let groups = mgr.add_files(&files, None, true).await?;
            let gid = groups[0].id.clone();
            let opts = GroupOptions {
                quality: parse_quality(&quality),
                max_width,
                max_height,
                stitch,
                target_size_mb,
                svg_scale,
                white_background: white_bg,
                destination: out_dir
                    .map(OutputDestination::Directory)
                    .unwrap_or(OutputDestination::SameAsSource),
                ..Default::default()
            };
            mgr.update_group(&gid, None, Some(preset), Some(opts))
                .await?;
            let done = mgr.run_queue(Some(&gid)).await?;
            println!("{}", serde_json::to_string_pretty(&done)?);
        }
        Cmd::Tools { tool } => match tool {
            ToolCmd::Faststart { input, output } => {
                let p = media_tools::mp4_faststart(&tools, &input, &output)?;
                println!("Optimized: {}", p.display());
            }
            ToolCmd::AudioImage {
                image,
                audio,
                output,
            } => {
                let p = media_tools::audio_image_to_video(
                    &tools,
                    &hw,
                    &image,
                    &audio,
                    &output,
                    QualityTier::Medium,
                    true,
                )?;
                println!("Created: {}", p.display());
            }
            ToolCmd::VideoToImages {
                input,
                out_dir,
                fps,
                format,
            } => {
                let imgs = media_tools::video_to_images(&tools, &input, &out_dir, fps, &format)?;
                println!("Extracted {} frame(s)", imgs.len());
            }
            ToolCmd::ExportTrack {
                input,
                stream,
                output,
            } => {
                let p = media_tools::export_track(&tools, &input, stream, &output)?;
                println!("Exported track {stream} -> {}", p.display());
            }
            ToolCmd::MultiPreset {
                input,
                out_dir,
                presets,
            } => {
                let opts = GroupOptions {
                    destination: OutputDestination::Directory(out_dir),
                    ..Default::default()
                };
                let res = media_tools::multi_preset_convert(
                    &tools,
                    &hw,
                    &registry,
                    &input,
                    &presets,
                    &opts,
                    DEFAULT_MAX_CONCURRENCY,
                    CancellationToken::new(),
                )
                .await?;
                println!("{}", serde_json::to_string_pretty(&res)?);
            }
            ToolCmd::Metadata {
                path,
                title,
                artist,
                album,
            } => {
                if title.is_some() || artist.is_some() || album.is_some() {
                    let meta = media_tools::write_metadata(
                        &tools,
                        &path,
                        &media_tools::MetadataUpdate {
                            title,
                            artist,
                            album,
                            ..Default::default()
                        },
                    )?;
                    println!("{}", serde_json::to_string_pretty(&meta)?);
                } else {
                    let meta = media_tools::read_metadata(&tools, &path)?;
                    println!("{}", serde_json::to_string_pretty(&meta)?);
                }
            }
        },
    }
    Ok(())
}
