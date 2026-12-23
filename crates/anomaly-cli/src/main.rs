//! The `anomaly` binary. Exit codes: 0 consistent, 1 anomalies, 2 unknown
//! or budget exhausted, 3 error.
#![forbid(unsafe_code)]

mod bench;
mod check_cmd;
mod cli;
mod completeness_cmd;
mod convert_cmd;
mod differential;
mod differential_cmp;
mod differential_sum;
mod dotenv;
mod elle_jvm;
mod elle_reference;
mod elle_reference_class;
mod elle_session;
mod elle_time;
mod enumerate_cmd;
mod experiment;
mod gate;
mod oracles;
mod plant;
mod run_cmd;
mod scenarios;
mod serial;
mod targets;
mod workload;

use clap::Parser;
use cli::{Cli, Cmd};
use std::process::ExitCode;

fn runtime() -> anyhow::Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?)
}

fn check(c: &cli::CheckArgs) -> anyhow::Result<i32> {
    let r = match elle_reference::load_elle(&c.file) {
        Some(h) => anomaly_core::check::check(
            &h?,
            &anomaly_core::check::CheckOptions {
                models: c.models.clone(),
                budget_ms: c.budget_ms,
                ..Default::default()
            },
        ),
        None => check_cmd::check_file(&c.file, &c.models, c.budget_ms, c.no_size_limit)?,
    };
    if c.json {
        println!("{}", serde_json::to_string_pretty(&r)?);
    } else {
        println!("{}", check_cmd::summary(&r));
    }
    Ok(check_cmd::status(&r) as i32)
}

fn explain(report: &std::path::Path, id: u32) -> anyhow::Result<i32> {
    let text = check_cmd::read_capped(report)?;
    let r: anomaly_history::Report = serde_json::from_str(&text)?;
    match check_cmd::explain(&r, id) {
        Some(s) => {
            print!("{s}");
            Ok(0)
        }
        None => anyhow::bail!("no anomaly with id {id} in the report"),
    }
}

fn dispatch(cli: Cli) -> anyhow::Result<i32> {
    let cwd = std::env::current_dir()?;
    let root = dotenv::repo_root(&cwd);
    let bad = dotenv::load(&root);
    if !bad.is_empty() {
        eprintln!("warning: .env lines {bad:?} are malformed and were ignored");
    }
    match cli.cmd {
        Cmd::Check(c) => check(&c),
        Cmd::Explain { report, id } => explain(&report, id),
        Cmd::Run(r) => {
            let args = r.into_args(root.join("runs"))?;
            runtime()?.block_on(run_cmd::run(args, &root))
        }
        Cmd::Init { target } => runtime()?
            .block_on(run_cmd::init(&target, &root))
            .map(|()| 0),
        Cmd::Convert { file, to, out } => convert_cmd::run(&file, &to, out.as_deref()),
        Cmd::Enumerate {
            preset,
            random,
            json,
        } => enumerate_cmd::run(&preset, random, json),
        Cmd::Completeness {
            sets,
            random,
            threads,
        } => completeness_cmd::run(&sets, random, threads),
        Cmd::ServeTurso {
            path,
            mode,
            tables,
            indexed,
        } => runtime()?
            .block_on(run_cmd::serve_turso(&path, &mode, &tables, &indexed))
            .map(|()| 0),
        other => evidence(other, &root),
    }
}

/// `anomaly differential`.
fn differential_cmd(c: Cmd) -> anyhow::Result<i32> {
    let Cmd::Differential {
        count,
        min_ops,
        max_ops,
        jobs,
        elle_timeout,
        elle_heap,
        elle_cycle_search_ms,
        out,
        name,
        brief,
        elle_per_model,
        elle_crosscheck,
        elle_skip,
        histories,
    } = c
    else {
        anyhow::bail!("differential_cmd needs Cmd::Differential");
    };
    if !elle_session::valid_heap(&elle_heap) {
        anyhow::bail!("--elle-heap {elle_heap:?} is not a JVM heap size");
    }
    differential::run(&differential::DiffArgs {
        count,
        min_ops,
        max_ops,
        histories,
        out,
        name,
        jobs,
        elle: elle_jvm::ElleConfig {
            heap: elle_heap,
            timeout: std::time::Duration::from_secs(elle_timeout),
            cycle_search_ms: Some(elle_cycle_search_ms),
            ..elle_jvm::ElleConfig::default()
        },
        brief,
        elle_per_model,
        elle_crosscheck,
        elle_skip,
    })
}

/// Commands that generate evidence files.
fn evidence(cmd: Cmd, root: &std::path::Path) -> anyhow::Result<i32> {
    match cmd {
        Cmd::Plant {
            seeds,
            budget,
            out,
            jobs,
            only,
            json,
        } => plant::run(&plant::PlantArgs {
            seeds,
            budget,
            out,
            jobs,
            json,
            only,
        }),
        Cmd::Experiment(e) => experiment_cmd(e, root),
        c @ Cmd::Differential { .. } => differential_cmd(c),
        Cmd::Bench {
            sizes,
            runs,
            families,
            data,
            out,
            adya_timeout,
        } => {
            let s: Vec<String> = sizes.iter().map(u64::to_string).collect();
            if let Some(f) = families
                .iter()
                .find(|f| !bench::FAMILIES.contains(&f.as_str()))
            {
                anyhow::bail!("unknown bench family {f:?} (expected a, c or d)");
            }
            let fam = if families.len() == bench::FAMILIES.len() {
                String::new()
            } else {
                format!(" --families {}", families.join(","))
            };
            bench::bench(&bench::BenchArgs {
                command: format!(
                    "anomaly bench --sizes {} --runs {runs}{fam} --data {} --out {} --adya-timeout {adya_timeout}",
                    s.join(","),
                    data.display(),
                    out.display()
                ),
                sizes,
                runs,
                families,
                data,
                out,
                adya_timeout: std::time::Duration::from_secs(adya_timeout),
            })
        }
        Cmd::BenchChild { file } => bench::child(&file),
        Cmd::ElleTime { file, model, cold } => elle_time::run(&file, &model, cold),
        Cmd::ElleReference {
            corpus,
            out,
            timeout,
        } => elle_reference::run(&elle_reference::RefArgs {
            corpus: corpus.unwrap_or_else(elle_reference::default_corpus),
            out,
            timeout,
        }),
        Cmd::Scenarios { out, pg } => {
            let mut by = format!("anomaly scenarios --out {}", out.display());
            if let Some(p) = &pg {
                by.push_str(" --pg ");
                by.push_str(&p.display().to_string());
            }
            scenarios::run_cmd(&out, pg.as_ref(), &by)
        }
        _ => anyhow::bail!("not an evidence command"),
    }
}

/// `anomaly experiment`.
fn experiment_cmd(e: cli::Experiment, root: &std::path::Path) -> anyhow::Result<i32> {
    match e {
        cli::Experiment::C2 {
            seeds,
            profiles,
            skew_processes,
            duration,
            max_txns,
            processes,
            out,
        } => {
            let a = experiment::C2Args {
                command: format!(
                    "anomaly experiment c2 --seeds {seeds} --profile {} --duration {duration} --max-txns {max_txns} --processes {processes} --skew-processes {skew_processes} --out {}",
                    profiles.join(","),
                    out.display()
                ),
                seeds,
                duration: run_cmd::parse_duration(&duration)?,
                max_txns,
                processes,
                skew_processes,
                profiles: profiles
                    .iter()
                    .map(|p| workload::parse_profile(p))
                    .collect::<anyhow::Result<_>>()?,
                out,
            };
            runtime()?.block_on(experiment::c2(&a, root))
        }
        cli::Experiment::Local {
            targets,
            workloads,
            seeds,
            duration,
            max_txns,
            out,
        } => {
            let a = experiment::LocalArgs {
                command: format!(
                    "anomaly experiment local --targets {} --workloads {} --seeds {seeds} --duration {duration} --max-txns {max_txns} --out {}",
                    targets.join(","),
                    workloads.join(","),
                    out.display()
                ),
                targets,
                workloads,
                seeds,
                duration: run_cmd::parse_duration(&duration)?,
                max_txns,
                out,
            };
            runtime()?.block_on(experiment::local(&a, root))
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match dispatch(cli) {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(3)),
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(3)
        }
    }
}
