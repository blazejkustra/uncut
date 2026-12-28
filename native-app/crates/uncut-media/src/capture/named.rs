use super::{Source, SourceKind};

/// The screen or window that an agent named, or the only screen when it named none.
pub fn named<'a>(sources: &'a [Source], name: Option<&str>) -> Option<&'a Source> {
    let Some(name) = name else {
        let mut screens = sources.iter().filter(|it| it.kind == SourceKind::Screen);
        return screens.next().filter(|_| screens.next().is_none());
    };
    let name = name.to_lowercase();
    let is_like = |text: &str| text.to_lowercase().contains(&name);
    let by_title = sources.iter().find(|it| is_like(&it.name));
    by_title.or_else(|| {
        sources
            .iter()
            .find(|it| it.app.as_deref().is_some_and(is_like))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(id: &str, kind: SourceKind, name: &str, app: Option<&str>) -> Source {
        Source {
            id: id.into(),
            kind,
            name: name.into(),
            app: app.map(str::to_string),
            place: [0.0, 0.0, 1280.0, 720.0],
        }
    }

    #[test]
    fn an_agent_names_a_window_by_its_title_or_app() {
        let mut sources = vec![
            source("screen:1", SourceKind::Screen, "Screen 1", None),
            source("window:2", SourceKind::Window, "Recipes", Some("Safari")),
        ];
        let id = |sources: &[Source], name| named(sources, name).map(|it| it.id.clone());
        assert_eq!(id(&sources, Some("safari")).as_deref(), Some("window:2"));
        assert_eq!(id(&sources, None).as_deref(), Some("screen:1"));
        assert_eq!(id(&sources, Some("Chrome")), None);
        sources.push(source("screen:3", SourceKind::Screen, "Screen 2", None));
        assert_eq!(id(&sources, None), None);
    }
}
