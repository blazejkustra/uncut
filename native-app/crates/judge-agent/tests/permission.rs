use std::path::Path;

#[test]
fn the_rules_answer_as_the_typescript_app() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../judge/agent/permission.jsonl");
    let verdict = judge_agent::check(&cases).unwrap();
    assert!(verdict.count > 1000);
    assert!(
        verdict.differences.is_empty(),
        "{}",
        verdict.differences.join("\n")
    );
}
