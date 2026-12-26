//! What the interface costs, printed with `--nocapture`. Limits hold for the release build.

use serde_json::json;

use crate::app::App;

const IS_FAST: bool = cfg!(not(debug_assertions));

#[test]
fn a_frame_of_two_thousand_items_is_quick() {
    let mut app = App::start(&["--sample", "large"]);
    let at = app.on_lane("V1", 10.0);
    let scroll = |across: i32| json!({ "do": "frames", "count": 300, "x": at.0, "y": at.1, "across": across });
    let whole = app.tell(scroll(-3));
    println!("the whole project: {whole}");
    app.picture("large");
    for _ in 0..4 {
        app.key("cmd+=");
    }
    let closer = app.tell(scroll(-9));
    println!("closer: {closer}");
    app.picture("large-closer");
    for frames in [&whole, &closer] {
        let draws = |at: &str| frames[at]["timeline"].as_u64().unwrap();
        assert!(draws("after") - draws("before") >= 298, "{frames}");
    }
    if IS_FAST {
        for frames in [whole, closer] {
            assert!(frames["p95_ms"].as_f64().unwrap() < 4.0, "{frames}");
        }
    }
}

#[test]
fn nothing_is_drawn_while_nothing_happens() {
    let mut app = App::film();
    app.wait();
    let seconds = if IS_FAST { 60.0 } else { 5.0 };
    let rest = app.tell(json!({ "do": "rest", "seconds": seconds }));
    println!("at rest: {rest}");
    assert_eq!(rest["before"], rest["after"], "{rest}");
    assert_eq!(rest["seconds_with_a_wanted_frame"], 0, "{rest}");
    if IS_FAST {
        assert!(rest["percent_of_a_core"].as_f64().unwrap() < 0.3, "{rest}");
    }
}
