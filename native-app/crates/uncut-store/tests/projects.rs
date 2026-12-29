mod common;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;

use common::{Place, renamed};
use serde_json::Value;
use uncut_model::Project;
use uncut_store::history::RowKind;
use uncut_store::{Loaded, NewProject, Reason, Recents};

fn file_names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn edit_by_hand(folder: &Path, edit: impl FnOnce(&mut Value)) {
    let file = folder.join("project.json");
    let mut project = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    edit(&mut project);
    fs::write(file, project.to_string()).unwrap();
}

#[test]
fn a_new_project_has_the_folders_and_an_empty_timeline() {
    let place = Place::new();
    let editor = place.create("First");
    let folder = place.folder("First");
    assert_eq!(editor.0.folder(), folder);
    assert_eq!(
        file_names(&folder),
        [
            ".cache",
            ".gitignore",
            "graphics",
            "history.db",
            "history.db-shm",
            "history.db-wal",
            "media",
            "project.json"
        ]
    );
    let text = fs::read_to_string(folder.join("project.json")).unwrap();
    let head = "{\n  \"format\": \"uncut/0\",\n  \"name\": \"First\",\n  \"canvas\": {\n    \"width\": 1920,\n    \"height\": 1080,\n    \"fps\": 30\n  },\n  \"textLooks\": 2,\n  \"media\": [],\n";
    assert!(text.starts_with(head), "{text}");
    assert_eq!(
        &Project::from_file_text(&text).unwrap(),
        &**editor.0.project()
    );
    assert_eq!((editor.0.revision(), editor.0.loaded()), (0, &Loaded::New));
    drop(editor);
    assert!(!file_names(&folder).iter().any(|name| name.contains('-')));
    assert!(file_names(&folder.join(".cache")).is_empty());
}

#[test]
fn a_project_is_not_created_over_something_or_with_a_bad_name() {
    let place = Place::new();
    drop(place.create("Taken"));
    let reason = |parent: &Path, name: &str| {
        let new = NewProject::new(parent, name);
        place.projects.create(&new).unwrap_err().reason
    };
    assert_eq!(reason(&place.path(), "Taken"), Reason::Exists);
    let long = "é".repeat(101);
    for name in [
        "", "a/b", "a:b", "a\u{7f}", ".hidden", " padded", "dot.", &long,
    ] {
        assert_eq!(reason(&place.path(), name), Reason::InvalidName, "{name:?}");
    }
    let mut titled = NewProject::new(place.path(), "3-4");
    titled.title = Some(" ".into());
    let refused = place.projects.create(&titled).unwrap_err();
    assert_eq!(refused.reason, Reason::InvalidName);
    titled.title = Some("3/4".into());
    let made = place.projects.create(&titled).unwrap();
    assert_eq!(made.project().name, "3/4");
    assert_eq!(reason(&place.path().join("no"), "X"), Reason::Missing);
    assert_eq!(reason(Path::new("here"), "X"), Reason::InvalidPath);
}

#[test]
fn a_folder_that_holds_no_project_is_refused_with_details() {
    let place = Place::new();
    let folder = place.folder("Bad");
    let refusal = || place.projects.open(&folder).unwrap_err();
    assert_eq!(
        refusal().message,
        format!("{} does not exist", folder.display())
    );
    fs::create_dir(&folder).unwrap();
    assert_eq!(
        refusal().message,
        format!("No project.json in {}", folder.display())
    );
    fs::write(folder.join("project.json"), "{ nope").unwrap();
    let error = refusal();
    assert_eq!(
        (error.reason, error.details[0].code),
        (Reason::Invalid, "json")
    );
    let no_main = r#"{"format":"uncut/0","name":"Bad","canvas":{"width":1920,"height":1080,"fps":30},"media":[],"tracks":[{"id":"t","kind":"text","name":"T","items":[]}]}"#;
    fs::write(folder.join("project.json"), no_main).unwrap();
    let error = refusal();
    assert_eq!(error.message, "project.json has 1 problem");
    assert_eq!(error.details[0].code, "main-track-count");
    assert!(!folder.join(".cache").exists());
}

#[test]
fn undo_and_its_labels_come_back_after_closing() {
    let place = Place::new();
    let mut editor = place.create("Restart");
    for id in ["a", "b", "c"] {
        editor.add_title(id);
    }
    editor.undo();
    drop(editor);

    let mut editor = place.open("Restart");
    assert_eq!(
        (editor.0.revision(), editor.0.loaded()),
        (4, &Loaded::Unchanged)
    );
    let (entries, total) = editor.0.history_entries(200);
    let entries: Vec<_> = entries
        .iter()
        .map(|entry| {
            (
                entry.row.revision,
                entry.row.label.as_str(),
                entry.is_current,
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            (3, "Add c", false),
            (2, "Add b", true),
            (1, "Add a", true),
            (0, "Created the project", true)
        ]
    );
    assert_eq!(total, 4);
    let edits: Vec<_> = editor.0.log().iter().map(|edit| edit.revision).collect();
    assert_eq!(edits, [1, 2]);
    editor.redo();
    assert_eq!(editor.titles(), ["a", "b", "c"]);
    for _ in 0..3 {
        editor.undo();
    }
    assert!(editor.titles().is_empty());
    assert!(editor.0.cursor().past.is_empty());
    assert_eq!(editor.0.undo_stop(), None);
}

#[test]
fn a_project_of_the_older_app_keeps_its_file_from_before_the_first_change() {
    const OLD_VERSION: &str = "project (old Uncut).json";
    let place = Place::new();
    let mut editor = place.create("Film");
    editor.add_title("made-here");
    drop(editor);
    let folder = place.folder("Film");
    assert!(!folder.join(OLD_VERSION).exists());
    edit_by_hand(&folder, |project| project["textLooks"] = 1.into());
    let before = fs::read_to_string(folder.join("project.json")).unwrap();
    let mut editor = place.open("Film");
    assert!(!folder.join(OLD_VERSION).exists());
    editor.add_title("first");
    editor.add_title("second");
    let kept = fs::read_to_string(folder.join(OLD_VERSION)).unwrap();
    assert_eq!(kept, before);
}

#[test]
fn a_change_made_while_closed_is_a_revision_undo_stops_at() {
    let place = Place::new();
    let mut editor = place.create("Outside");
    editor.add_title("mine");
    drop(editor);
    edit_by_hand(&place.folder("Outside"), |project| {
        project["tracks"][0]["items"][0]["text"] = "From git".into();
        let theirs = common::title("theirs", 30);
        project["tracks"][0]["items"]
            .as_array_mut()
            .unwrap()
            .push(theirs);
    });

    let mut editor = place.open("Outside");
    let lines = vec!["Added theirs".to_string(), "Changed mine".to_string()];
    assert_eq!(editor.0.revision(), 2);
    assert_eq!(editor.0.loaded(), &Loaded::Changed(lines));
    assert!(editor.0.cursor().past.is_empty());
    assert!(
        editor
            .0
            .undo_stop()
            .unwrap()
            .starts_with("Undo stops at the change")
    );
    let (entries, _) = editor.0.history_entries(200);
    assert_eq!(entries[0].row.label, "Changed outside Uncut");
    assert!(entries.iter().all(|entry| entry.is_current));
    let before = editor.0.restore(1).unwrap().project;
    assert_eq!(before.tracks[0].items.len(), 1);
    drop(editor);
    assert_eq!(place.open("Outside").0.revision(), 2);
}

#[test]
fn a_change_made_while_open_is_never_overwritten() {
    let place = Place::new();
    let mut editor = place.create("Hand");
    editor.add_title("one");
    let folder = place.folder("Hand");
    edit_by_hand(&folder, |project| project["name"] = "By hand".into());
    let by_hand = fs::read_to_string(folder.join("project.json")).unwrap();
    assert!(editor.0.is_changed_on_disk());
    let error = editor
        .save(renamed(editor.0.project(), "Mine"), "Rename")
        .unwrap_err();
    assert_eq!(error.reason, Reason::ChangedOnDisk);
    assert_eq!(
        fs::read_to_string(folder.join("project.json")).unwrap(),
        by_hand
    );

    fs::write(folder.join("project.json"), "{ broken").unwrap();
    assert_eq!(editor.0.reload().unwrap_err().reason, Reason::Invalid);
    assert_eq!((editor.0.revision(), editor.titles()), (1, vec!["one"]));

    fs::write(folder.join("project.json"), &by_hand).unwrap();
    assert!(editor.0.reload().unwrap());
    assert_eq!(editor.0.project().name, "By hand");
    assert_eq!(
        editor.0.loaded().to_string(),
        "Reloaded project.json after it was changed outside Uncut (Renamed the project to \"By hand\")"
    );
    assert!(editor.0.undo_stop().is_some());
    assert_eq!(place.projects.recents().list()[0].name, "By hand");
    editor.add_title("two");
    editor.undo();
    assert_eq!(editor.titles(), ["one"]);
    assert!(editor.0.cursor().past.is_empty());

    let text = fs::read_to_string(folder.join("project.json")).unwrap();
    fs::write(folder.join("project.json"), text + "\n").unwrap();
    assert!(!editor.0.reload().unwrap());
    assert_eq!(editor.0.revision(), 4);
    editor.add_title("three");
}

#[test]
fn one_opener_at_a_time() {
    let place = Place::new();
    let mut editor = place.create("Locked");
    editor.add_title("a");
    let folder = place.folder("Locked");
    let error = place.projects.open(&folder).unwrap_err();
    assert_eq!(error.reason, Reason::OpenElsewhere);
    assert_eq!(
        error.message,
        "This project is open in another Uncut window."
    );
    assert_eq!(error.holder, Some(std::process::id()));
    editor.0.reopen().unwrap();
    assert_eq!((editor.0.revision(), editor.titles()), (1, vec!["a"]));
    assert!(place.projects.open(&folder).is_err());
    drop(editor);
    assert!(place.projects.open(&folder).is_ok());
}

#[test]
fn a_project_that_is_replaced_while_it_is_open_has_one_owner() {
    let place = Place::new();
    let mut before = place.create("Film");
    before.add_title("a");
    let [folder, backup] = ["Film", "Backup"].map(|name| place.folder(name));
    let copied = Command::new("cp")
        .arg("-R")
        .args([&folder, &backup])
        .status();
    assert!(copied.unwrap().success());
    fs::remove_dir_all(&folder).unwrap();
    fs::rename(&backup, &folder).unwrap();

    let mut now = place.open("Film");
    let late = before.save(renamed(before.0.project(), "Late"), "Rename");
    assert_eq!(late.unwrap_err().reason, Reason::OpenElsewhere);
    now.add_title("b");
    drop(before);
    assert!(place.projects.open(&folder).is_err());

    fs::remove_dir_all(folder.join(".cache")).unwrap();
    now.add_title("c");
    assert!(place.projects.open(&folder).is_err());
    assert_eq!(now.titles(), ["a", "b", "c"]);
}

#[test]
fn a_read_only_folder_opens_without_a_guard_and_without_saving_history() {
    let place = Place::new();
    drop(place.create("Fixed"));
    let folder = place.folder("Fixed");
    let allow = |mode| {
        for path in [folder.join(".cache"), folder.clone()] {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    allow(0o555);
    let for_an_agent = place.projects.clone().giving_way().open(&folder);
    let mut editor = place.open("Fixed");
    let problem = editor.0.history().problem().unwrap().to_string();
    let error = editor
        .save(renamed(editor.0.project(), "Other"), "Rename")
        .unwrap_err();
    allow(0o755);
    assert!(
        problem.starts_with("history.db can't be written in this folder"),
        "{problem}"
    );
    assert_eq!(error.reason, Reason::Io);
    assert_eq!(
        (editor.0.revision(), editor.0.project().name.as_str()),
        (1, "Fixed")
    );
    let refused = for_an_agent.unwrap_err();
    assert_eq!(refused.reason, Reason::Io);
    assert!(
        refused.message.contains("open.lock can't be written"),
        "{refused}"
    );
}

#[test]
fn a_damaged_history_never_stops_a_project_from_opening() {
    let place = Place::new();
    let mut editor = place.create("Damaged");
    editor.add_title("kept");
    drop(editor);
    let garbage = "garbage ".repeat(1000);
    fs::write(place.history("Damaged"), &garbage).unwrap();

    let mut editor = place.open("Damaged");
    assert!(editor.0.revision() > 1);
    assert_eq!(
        editor.0.history().problem(),
        Some(
            "history.db is damaged (file is not a database). Undo and History work until the project is closed, but aren't saved. Move history.db out of the project folder to start a new one."
        )
    );
    editor.add_title("more");
    editor.undo();
    assert_eq!(editor.titles(), ["kept"]);
    drop(editor);
    assert_eq!(
        fs::read_to_string(place.history("Damaged")).unwrap(),
        garbage
    );

    fs::remove_file(place.history("Damaged")).unwrap();
    let editor = place.open("Damaged");
    let label = &editor.0.history().row(editor.0.revision()).unwrap().label;
    assert_eq!(label, "Opened project.json: the history starts here");
    assert!(editor.0.history().is_saved());
}

#[test]
fn a_linked_project_file_stays_a_link() {
    let place = Place::new();
    drop(place.create("Linked"));
    let file = place.folder("Linked").join("project.json");
    let target = place.folder("Linked").join("target.json");
    fs::rename(&file, &target).unwrap();
    symlink(&target, &file).unwrap();
    let mut editor = place.open("Linked");
    editor.add_title("a");
    assert!(file.is_symlink());
    assert!(fs::read_to_string(&target).unwrap().contains("text.title"));
    assert!(
        !file_names(&place.folder("Linked"))
            .iter()
            .any(|name| name.contains("tmp"))
    );
}

#[test]
fn a_project_whose_own_files_lead_out_of_it_is_not_opened() {
    for name in [
        "project.json",
        "history.db",
        "history.db-wal",
        "history.db-shm",
        "history.db-journal",
        ".cache/open.lock",
        ".cache/pending-revision.json",
        ".cache",
    ] {
        for is_there in [true, false] {
            let place = Place::new();
            drop(place.create("Sent"));
            let file = place.folder("Sent").join(name);
            let target = place.path().join("elsewhere");
            if file.exists() {
                fs::rename(&file, &target).unwrap();
            } else {
                fs::write(&target, "mine").unwrap();
            }
            if !is_there {
                fs::rename(&target, place.path().join("away")).unwrap();
            }
            let bytes = fs::read(&target).ok();
            symlink(&target, &file).unwrap();
            let before = file_names(&place.path());

            let error = place.projects.open(&place.folder("Sent")).unwrap_err();
            assert_eq!(error.reason, Reason::InvalidPath, "{name}");
            let named = format!("This project can't be opened. \"{name}");
            assert!(error.message.starts_with(&named), "{}", error.message);
            assert!(place.projects.duplicate(&place.folder("Sent")).is_err());
            assert_eq!(fs::read(&target).ok(), bytes, "{name}");
            assert_eq!(file_names(&place.path()), before, "{name}");
        }
    }
}

#[test]
fn a_project_behind_a_link_opens_and_saves() {
    let place = Place::new();
    drop(place.create("Real"));
    let link = place.path().join("Link.uncut");
    symlink(place.folder("Real"), &link).unwrap();
    let mut editor = place.open("Link");
    editor.add_title("a");
    assert!(editor.0.history().is_saved());
    drop(editor);
    assert!(link.is_symlink());
    assert_eq!(place.open("Real").titles(), ["a"]);
}

#[test]
fn a_file_that_starts_to_lead_out_while_the_project_is_open_is_not_written() {
    let place = Place::new();
    let mut editor = place.create("Swapped");
    let file = place.folder("Swapped").join("project.json");
    let target = place.path().join("elsewhere.json");
    fs::copy(&file, &target).unwrap();
    fs::remove_file(&file).unwrap();
    symlink(&target, &file).unwrap();
    let before = fs::read(&target).unwrap();
    let project = renamed(editor.0.project(), "Other");
    assert!(editor.save(project, "Rename").is_err());
    assert_eq!(fs::read(&target).unwrap(), before);
}

#[test]
fn a_byte_order_mark_is_no_change() {
    let place = Place::new();
    drop(place.create("Marked"));
    let file = place.folder("Marked").join("project.json");
    let marked = [b"\xef\xbb\xbf".as_slice(), &fs::read(&file).unwrap()].concat();
    fs::write(&file, marked).unwrap();
    let mut editor = place.open("Marked");
    assert_eq!(editor.0.loaded(), &Loaded::Unchanged);
    editor.add_title("a");
}

#[test]
fn a_big_project_file_with_unknown_fields_keeps_them() {
    let place = Place::new();
    let mut editor = place.create("Odd");
    let project = Project::from_file_text(&editor.0.project().to_file_text()).unwrap();
    let mut project = project;
    project.extra.insert("b".to_string(), 1.into());
    project.extra.insert("a".to_string(), 2.into());
    editor.save(project.into(), "Odd").unwrap();
    editor.undo();
    editor.redo();
    let text = fs::read_to_string(place.folder("Odd").join("project.json")).unwrap();
    assert!(text.ends_with("  \"b\": 1,\n  \"a\": 2\n}\n"), "{text}");
}

#[test]
fn recent_projects_are_newest_first_and_forget_the_missing() {
    let place = Place::new();
    for name in ["R1", "R2", "R3"] {
        drop(place.create(name));
    }
    drop(place.open("R1"));
    let names = |recents: &Recents| -> Vec<String> {
        recents
            .list()
            .into_iter()
            .map(|recent| recent.name)
            .collect()
    };
    let recents = place.projects.recents();
    assert_eq!(names(recents), ["R1", "R3", "R2"]);
    symlink(place.folder("R2"), place.path().join("link.uncut")).unwrap();
    recents.touch(&place.path().join("link.uncut"), "R2");
    assert_eq!(names(recents), ["R2", "R1", "R3"]);
    fs::remove_dir_all(place.folder("R1")).unwrap();
    assert_eq!(names(recents), ["R2", "R3"]);
    let text = fs::read_to_string(place.path().join("data/recents.json")).unwrap();
    assert!(!text.contains("R1"));
}

#[test]
fn a_rename_shows_in_the_recent_projects() {
    let place = Place::new();
    let mut editor = place.create("Before");
    editor
        .save(renamed(editor.0.project(), "After"), "Rename")
        .unwrap();
    assert_eq!(place.projects.recents().list()[0].name, "After");
    assert_eq!(
        editor.0.history().rows().last().unwrap().kind,
        RowKind::Edit
    );
}

#[test]
fn a_broken_project_opens_at_its_last_good_version_and_the_broken_file_stays() {
    let place = Place::new();
    let folder = place.folder("Film");
    let mut editor = place.create("Film");
    for id in ["a", "b"] {
        editor.add_title(id);
    }
    drop(editor);
    assert_eq!(place.projects.broken(&folder).unwrap(), None);
    let good = fs::read_to_string(folder.join("project.json")).unwrap();

    for (name, times) in [("project (broken).json", 1), ("project (broken 2).json", 2)] {
        edit_by_hand(&folder, |project| {
            project["tracks"][0]["items"][1]["duration"] = "long".into();
        });
        let ours = fs::read_to_string(folder.join("project.json")).unwrap();
        let broken = place.projects.broken(&folder).unwrap().unwrap();
        assert_eq!(
            broken.why,
            "The clip \"b\" at 0:01 on the track \"Text\": its duration must be a whole number."
        );
        assert_eq!(broken.last_good.map(|row| row.revision), Some(2));
        let refused = place.projects.open(&folder).unwrap_err();
        assert_eq!(refused.reason, Reason::Invalid);

        let open = place.projects.open_last_good(&folder).unwrap();
        assert_eq!((open.revision(), open.loaded()), (2, &Loaded::Unchanged));
        assert_eq!(open.cursor().past.len(), 2);
        drop(open);
        assert_eq!(
            fs::read_to_string(folder.join("project.json")).unwrap(),
            good
        );
        assert_eq!(fs::read_to_string(folder.join(name)).unwrap(), ours);
        let kept = file_names(&folder);
        let kept = kept.iter().filter(|name| name.contains("broken")).count();
        assert_eq!(kept, times);
    }
}

#[test]
fn a_broken_project_without_a_history_stays_as_it_is() {
    let place = Place::new();
    let folder = place.folder("Copied");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("project.json"), "{ \"format\": ").unwrap();
    let broken = place.projects.broken(&folder).unwrap().unwrap();
    assert_eq!(broken.last_good, None);
    assert!(broken.why.contains("ends in the middle"), "{}", broken.why);
    assert!(place.projects.open_last_good(&folder).is_err());
    assert_eq!(file_names(&folder), [".cache", "project.json"]);
}
