use std::process::Command;

#[test]
fn the_server_answers_as_the_recorded_one() {
    let output = Command::new(env!("CARGO_BIN_EXE_judge-protocol"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}{errors}");
}
