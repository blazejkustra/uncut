//! The media of the library as a list and as tiles, and what is asked before one is removed.

use crate::app::{App, At, middle};
use crate::real::{Place, clips, import};

fn media_in_order(app: &mut App) -> Vec<String> {
    let tree = app.tree();
    let names = tree.iter().filter_map(|node| node["name"].as_str());
    let names = names.filter_map(|name| name.strip_prefix("More for "));
    names.map(str::to_string).collect()
}

#[test]
fn media_are_sorted_listed_scrubbed_and_removed() {
    let place = Place::new();
    let mut app = place.open();
    let long = place.clip("beach.mp4", 3);
    let short = place.clip("alps.mp4", 1);
    import(&mut app, &[&long, &short]);
    assert_eq!(media_in_order(&mut app), ["beach.mp4", "alps.mp4"]);
    app.press("View and sort");
    app.press("By name");
    assert_eq!(media_in_order(&mut app), ["alps.mp4", "beach.mp4"]);

    app.press("View and sort");
    app.press("List");
    app.wait();
    let row = middle(&app.find("beach.mp4, 0:03").unwrap());
    let picture = At(36.0, row.1);
    app.pointer("move", picture, 0, "");
    app.picture("media-list");

    app.press("Add beach.mp4 to the end of the main track");
    app.wait();
    assert_eq!(clips(&mut app, "V1").len(), 1);
    app.press("More for beach.mp4");
    app.press("Remove from the project");
    app.wait();
    app.picture("media-remove");
    assert!(app.says("Remove beach.mp4 from the project?"));
    app.press("Remove");
    app.wait();
    assert_eq!(media_in_order(&mut app), ["alps.mp4"]);
    assert!(clips(&mut app, "V1").is_empty());
    assert!(long.exists(), "the file stays");
    app.key("cmd+z");
    app.wait();
    assert_eq!(clips(&mut app, "V1").len(), 1);
}

#[test]
fn heights_of_tracks_are_kept_for_the_next_time() {
    let place = Place::new();
    let mut app = place.open();
    let height = |app: &mut App| app.number_in("/lanesTop/1/1");
    let before = height(&mut app);
    let (at, down) = (app.on_lane("V1", 0.0), app.number_in("/lanesAt/1"));
    let edge = At(60.0, down + app.number_in("/lanesTop/2/0") - 1.0);
    app.drag(edge, At(60.0, edge.1 + 40.0), "");
    app.wait();
    let taller = height(&mut app);
    assert!(taller > before + 30.0, "{before} {taller} {at:?}");
    assert!(app.quit());
    let mut app = place.open();
    assert_eq!(height(&mut app), taller);
}
