//! Boxes on the frames of a video, as JSON.

use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Value, json};
use uncut_core::clip_box::Rect;
use uncut_core::vision::{Face, Faces, Sight};

type Leads = Vec<(f64, Option<Rect>)>;

fn boxed(area: &Rect) -> Value {
    let short = |side: f64| (side * 1e4).round() / 1e4;
    json!([short(area.x), short(area.y), short(area.w), short(area.h)])
}

fn read_box(value: &Value) -> Option<Rect> {
    let side = |at: usize| value.get(at)?.as_f64();
    Some(Rect {
        x: side(0)?,
        y: side(1)?,
        w: side(2)?,
        h: side(3)?,
    })
}

fn read_all<T>(list: &Value, read: impl Fn(&Value) -> Option<T>) -> Option<Vec<T>> {
    list.as_array()?.iter().map(read).collect()
}

fn read(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

pub fn write_faces(path: &Path, faces: &Faces) -> io::Result<()> {
    let each = faces.faces.iter().map(|face| {
        let boxes: Vec<_> = face.boxes.iter().map(boxed).collect();
        json!({ "id": face.id, "frames": face.frames, "boxes": boxes })
    });
    let each: Vec<_> = each.collect();
    let text = json!({ "times": faces.times, "faces": each }).to_string();
    fs::write(path, text)
}

pub fn read_faces(path: &Path) -> Option<Faces> {
    let stored = read(path)?;
    let times = read_all(&stored["times"], Value::as_f64)?;
    let faces = read_all(&stored["faces"], |face| {
        let frames = read_all(&face["frames"], |frame| {
            usize::try_from(frame.as_u64()?)
                .ok()
                .filter(|frame| *frame < times.len())
        })?;
        let boxes = read_all(&face["boxes"], read_box)?;
        (frames.len() == boxes.len()).then_some(())?;
        Some(Face {
            id: face["id"].as_u64()?.try_into().ok()?,
            frames,
            boxes,
        })
    })?;
    Some(Faces { times, faces })
}

pub fn write_leads(path: &Path, leads: &Leads) -> io::Result<()> {
    let each = leads
        .iter()
        .map(|(seconds, lead)| json!([seconds, lead.as_ref().map(boxed)]));
    fs::write(path, Value::from(each.collect::<Vec<_>>()).to_string())
}

pub fn read_leads(path: &Path) -> Option<Leads> {
    read_all(&read(path)?, |lead| {
        Some((lead.get(0)?.as_f64()?, read_box(lead.get(1)?)))
    })
}

/// The faces and the people at each moment.
pub fn write_people(path: &Path, sights: &[Sight]) -> io::Result<()> {
    let boxes = |areas: &[Rect]| areas.iter().map(boxed).collect::<Value>();
    let each = sights
        .iter()
        .map(|sight| json!([sight.seconds, boxes(&sight.faces), boxes(&sight.people)]));
    fs::write(path, Value::from(each.collect::<Vec<_>>()).to_string())
}

pub fn read_people(path: &Path) -> Option<Vec<Sight>> {
    read_all(&read(path)?, |sight| {
        Some(Sight {
            seconds: sight.get(0)?.as_f64()?,
            faces: read_all(sight.get(1)?, read_box)?,
            people: read_all(sight.get(2)?, read_box)?,
            salient: None,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_come_back_as_they_were_written() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("faces.json");
        let area = Rect {
            x: 0.1,
            y: 0.2,
            w: 0.25,
            h: 0.5,
        };
        let faces = Faces {
            times: vec![0.0, 0.04],
            faces: vec![Face {
                id: 2,
                frames: vec![1],
                boxes: vec![area],
            }],
        };
        write_faces(&path, &faces).unwrap();
        assert_eq!(read_faces(&path), Some(faces));
        let leads = vec![(0.0, None), (0.1, Some(area))];
        write_leads(&path, &leads).unwrap();
        assert_eq!(read_leads(&path), Some(leads));
        assert_eq!(read_faces(&path), None);
        let sight = Sight {
            seconds: 0.25,
            faces: vec![area],
            people: vec![area, area],
            salient: None,
        };
        write_people(&path, std::slice::from_ref(&sight)).unwrap();
        assert_eq!(read_people(&path), Some(vec![sight]));
    }
}
