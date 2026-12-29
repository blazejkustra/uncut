//! Short names for folders and sizes.

/// "~/Movies" for a folder in the user's own.
pub fn short_path(path: &str, home: Option<&str>) -> String {
    let own = std::env::var("HOME").ok();
    let home = home.map(str::to_string).or(own);
    match home.and_then(|home| path.strip_prefix(home.as_str()).map(str::to_string)) {
        Some(inside) => format!("~{inside}"),
        None => path.to_string(),
    }
}

pub fn ratio(width: f64, height: f64) -> String {
    let known = [
        (16.0, 9.0),
        (9.0, 16.0),
        (1.0, 1.0),
        (4.0, 5.0),
        (21.0, 9.0),
    ];
    let near = known
        .into_iter()
        .min_by(|a, b| {
            let off = |it: &(f64, f64)| (it.0 / it.1 - width / height).abs();
            off(a).total_cmp(&off(b))
        })
        .unwrap_or((16.0, 9.0));
    format!("{}:{}", near.0, near.1)
}

pub fn size_name(width: f64, height: f64) -> String {
    match width.min(height) as u32 {
        2160 => "4K".to_string(),
        side => format!("{side}p"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_have_their_common_names() {
        assert_eq!(ratio(1920.0, 1080.0), "16:9");
        assert_eq!(ratio(2560.0, 1080.0), "21:9");
        assert_eq!(ratio(1080.0, 1350.0), "4:5");
        assert_eq!(size_name(3840.0, 2160.0), "4K");
        assert_eq!(size_name(1080.0, 1920.0), "1080p");
    }

    #[test]
    fn the_own_folder_is_short() {
        assert_eq!(short_path("/Users/a/Movies", Some("/Users/a")), "~/Movies");
        assert_eq!(short_path("/Volumes/T7", Some("/Users/a")), "/Volumes/T7");
    }
}
