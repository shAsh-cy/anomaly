//! Generated files are up to date: the JSON Schemas in `docs/schema/` and
//! the TypeScript types in `web/src/gen/types.ts`. Run with
//! `ANOMALY_BLESS=1` to regenerate (`make gen`).
#![allow(clippy::expect_used)] // test code

use anomaly_history::{class, header, op, pred, proof, report};
use std::path::PathBuf;
use ts_rs::TS;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn typescript() -> String {
    let decls = [
        header::Family::decl(),
        header::Header::decl(),
        pred::Pred::decl(),
        op::OpType::decl(),
        op::PredRow::decl(),
        op::AggFn::decl(),
        op::Mop::decl(),
        op::Op::decl(),
        class::CycleBase::decl(),
        class::OrderTag::decl(),
        class::NonCycle::decl(),
        class::AnomalyClass::decl(),
        proof::EdgeKind::decl(),
        proof::EdgeSource::decl(),
        proof::RuleId::decl(),
        proof::VersionInfo::decl(),
        proof::Justification::decl(),
        report::Verdict::decl(),
        report::ModelVerdict::decl(),
        report::WitnessEdge::decl(),
        report::TxnRef::decl(),
        report::Anomaly::decl(),
        report::StageTiming::decl(),
        report::Counts::decl(),
        report::Report::decl(),
    ];
    let mut out =
        String::from("// Generated from crates/anomaly-history by `make gen`. Do not edit.\n\n");
    for d in decls {
        out.push_str("export ");
        out.push_str(&d);
        out.push_str("\n\n");
    }
    out.truncate(out.trim_end().len());
    out.push('\n');
    out
}

fn schema<T: schemars::JsonSchema>() -> String {
    let s = schemars::schema_for!(T);
    let mut j = serde_json::to_string_pretty(&s).expect("schema serialises");
    j.push('\n');
    j
}

fn check(rel: &str, want: &str) {
    let path = root().join(rel);
    if std::env::var_os("ANOMALY_BLESS").is_some() {
        std::fs::create_dir_all(path.parent().expect("has parent")).expect("mkdir");
        std::fs::write(&path, want).expect("write generated file");
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(have == want, "{rel} is stale; run `make gen`");
}

#[test]
fn generated_files_are_current() {
    check("web/src/gen/types.ts", &typescript());
    check(
        "docs/schema/history-header.schema.json",
        &schema::<header::Header>(),
    );
    check("docs/schema/history.schema.json", &schema::<op::Op>());
    check(
        "docs/schema/report.schema.json",
        &schema::<report::Report>(),
    );
}
