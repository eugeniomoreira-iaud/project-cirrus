//! `nebula-convert` — build a Potree 2.0 octree from LAS/LAZ/E57/PLY files.

use clap::Parser;
use indicatif::{ProgressBar, ProgressStyle};
use nebula_core::convert::{convert, CancelToken, ConvertOptions, NormalsMode, Pass, Progress};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

#[derive(Parser, Debug)]
#[command(
    name = "nebula-convert",
    version,
    about = "Convert point clouds (LAS/LAZ/E57/PLY) into a Potree 2.0 octree",
    long_about = "Convert point clouds (LAS/LAZ/E57/PLY) into a Potree 2.0 octree.\n\n\
                  Output is written to <out>.octree.partial/ and renamed on success. \
                  Interrupting the run (Ctrl-C) leaves that partial directory behind; \
                  re-run with --force to replace it."
)]
struct Args {
    /// Input point cloud files.
    #[arg(required = true)]
    inputs: Vec<PathBuf>,

    /// Output octree directory; must end with .octree
    #[arg(short = 'o', long = "output")]
    output: PathBuf,

    /// Root node point spacing in metres (default: cube edge / 128)
    #[arg(long)]
    spacing: Option<f64>,

    /// Memory budget, e.g. 512M, 8G, or a plain byte count (default: 60% of RAM)
    #[arg(long, value_parser = parse_size)]
    memory: Option<u64>,

    /// Worker threads (default: one per core)
    #[arg(long)]
    threads: Option<usize>,

    /// Replace an existing output or leftover .partial directory
    #[arg(long)]
    force: bool,

    /// Estimate a normal per point by PCA over 16 neighbours
    #[arg(long)]
    normals: bool,

    /// Re-estimate normals even when the source has them; implies --normals
    #[arg(long)]
    recompute_normals: bool,
}

/// Parses sizes in bytes with optional binary K, M, or G suffixes.
fn parse_size(s: &str) -> Result<u64, String> {
    let value = s.trim();
    if value.is_empty() {
        return Err("empty size".to_string());
    }
    let (digits, multiplier) = match value.chars().last().unwrap() {
        c if c.eq_ignore_ascii_case(&'k') => (&value[..value.len() - 1], 1024u64),
        c if c.eq_ignore_ascii_case(&'m') => (&value[..value.len() - 1], 1024 * 1024),
        c if c.eq_ignore_ascii_case(&'g') => (&value[..value.len() - 1], 1024 * 1024 * 1024),
        _ => (value, 1),
    };
    let number: u64 = digits
        .trim()
        .parse()
        .map_err(|error| format!("invalid size '{s}': {error}"))?;
    number
        .checked_mul(multiplier)
        .ok_or_else(|| format!("size '{s}' overflows u64"))
}

fn bar_for(pass: Pass, total: u64) -> ProgressBar {
    let bar = ProgressBar::new(total);
    let label = match pass {
        Pass::Bounds => "bounds  ",
        Pass::Chunking => "chunking",
        Pass::Normals => "normals ",
        Pass::Indexing => "indexing",
        Pass::Finalize => "finalize",
    };
    bar.set_style(
        ProgressStyle::with_template("{prefix} [{bar:40}] {pos}/{len} {msg}")
            .unwrap()
            .progress_chars("=> "),
    );
    bar.set_prefix(label);
    bar
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let args = Args::parse();
    let options = ConvertOptions {
        inputs: args.inputs,
        output: args.output,
        spacing: args.spacing,
        memory_budget: args.memory,
        threads: args.threads,
        force: args.force,
        normals: if args.recompute_normals {
            NormalsMode::Recompute
        } else if args.normals {
            NormalsMode::Estimate
        } else {
            NormalsMode::Off
        },
    };

    let current: Mutex<Option<(Pass, ProgressBar)>> = Mutex::new(None);
    let render = |progress: Progress| {
        let mut slot = current.lock().unwrap();
        let new_pass = match slot.as_ref() {
            Some((pass, _)) => *pass != progress.pass,
            None => true,
        };
        if new_pass {
            if let Some((_, old)) = slot.take() {
                old.finish();
            }
            *slot = Some((progress.pass, bar_for(progress.pass, progress.total)));
        }
        let (_, bar) = slot.as_ref().unwrap();
        bar.set_length(progress.total);
        bar.set_position(progress.done);
        bar.set_message(match progress.eta {
            Some(eta) => format!("eta {}s", eta.as_secs()),
            None => String::new(),
        });
    };

    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let result = convert(&options, &render, &cancel);
    if let Some((_, bar)) = current.lock().unwrap().take() {
        bar.finish_and_clear();
    }

    match result {
        Ok(report) => println!(
            "{} points, {} nodes, depth {} -> {}",
            report.points,
            report.nodes,
            report.depth,
            report.output.display()
        ),
        Err(error) => {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_size;

    #[test]
    fn parses_plain_bytes_and_binary_suffixes() {
        assert_eq!(parse_size("12345").unwrap(), 12_345);
        assert_eq!(parse_size("512M").unwrap(), 512 * 1024 * 1024);
        assert_eq!(parse_size("8G").unwrap(), 8 * 1024 * 1024 * 1024);
        assert_eq!(parse_size("4k").unwrap(), 4096);
        assert_eq!(parse_size(" 16g ").unwrap(), 16 * 1024 * 1024 * 1024);
    }

    #[test]
    fn rejects_invalid_and_overflowing_sizes() {
        assert!(parse_size("").is_err());
        assert!(parse_size("abc").is_err());
        assert!(parse_size("1.5G").is_err());
        assert!(parse_size("18446744073709551615G").is_err());
        assert!(parse_size("99999999999999999999G").is_err());
    }
}
