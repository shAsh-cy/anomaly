use super::*;

#[test]
fn small_differential() {
    let dir = std::env::temp_dir().join(format!("anomaly-diff-{}", std::process::id()));
    let a = DiffArgs {
        count: 5,
        min_ops: 10,
        max_ops: 60,
        histories: vec![],
        out: dir.clone(),
        name: "results.json".into(),
        jobs: 2,
        elle: ElleConfig::default(),
        brief: false,
        elle_per_model: false,
        elle_crosscheck: 2,
        elle_skip: vec!["refdb-ru".into()],
    };
    assert!(command(&a).contains("--count 5"));
    if Adya::find(&dir.join("s")).is_some() {
        assert_eq!(run(&a).unwrap(), 0);
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("results.json")).unwrap())
                .unwrap();
        assert_eq!(v["rows"].as_array().unwrap().len(), 5 * 8);
        assert_eq!(v["histories"].as_array().unwrap().len(), 5);
    }
    let (src, h) = engine(2, &a);
    assert_eq!(src.label, "refdb-si");
    assert_eq!(core_verdicts(&h).0.len(), 8);
    let _ = std::fs::remove_dir_all(dir);
}
