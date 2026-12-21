use std::path::PathBuf;

fn workflow_files() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("yml" | "yaml")))
        .collect()
}

#[test]
fn checkout_ref_never_comes_from_the_tag_input() {
    let mut offenders = Vec::new();
    for path in workflow_files() {
        let text = std::fs::read_to_string(&path).unwrap();
        for (n, line) in text.replace("\r\n", "\n").lines().enumerate() {
            let t = line.trim();
            if t.starts_with("ref:") && t.contains("inputs.tag") {
                offenders.push(format!("{}:{}: {}", path.display(), n + 1, t));
            }
        }
    }
    assert!(offenders.is_empty(), "{offenders:#?}");
}

#[test]
fn workflows_are_found() {
    assert!(!workflow_files().is_empty());
}
