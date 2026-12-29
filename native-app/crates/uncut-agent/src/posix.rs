//! `node:path` for POSIX paths. Every base here is absolute.

/// `isAbsolute(path) ? resolve(path) : resolve(base, path)`.
pub fn resolve(base: &str, path: &str) -> String {
    if path.starts_with('/') {
        return normal(path);
    }
    normal(&format!("{base}/{path}"))
}

/// `join(base, path)` for an absolute base.
pub fn join(base: &str, path: &str) -> String {
    normal(&format!("{base}/{path}"))
}

fn normal(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

/// `relative(folder, path)`, when the path is the folder or in it.
pub fn below<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    if folder == "/" {
        return path.strip_prefix('/');
    }
    let rest = path.strip_prefix(folder)?;
    if rest.is_empty() {
        return Some(rest);
    }
    rest.strip_prefix('/')
}

pub fn basename(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    path.rsplit('/').next().unwrap_or(path)
}

pub fn dirname(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    match path.rfind('/') {
        Some(0) | None => "/",
        Some(at) => &path[..at],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_made_as_node_makes_them() {
        assert_eq!(resolve("/a/b", "../c//d/./e/"), "/a/c/d/e");
        assert_eq!(resolve("/a", "/x/../../y"), "/y");
        assert_eq!(join("/", "tmp"), "/tmp");
        assert_eq!(dirname("/a"), "/");
        assert_eq!(basename("/a/b/"), "b");
        assert_eq!(below("/a/b/c", "/a/b"), Some("c"));
        assert_eq!(below("/a/bc", "/a/b"), None);
        assert_eq!(below("/a", "/"), Some("a"));
    }
}
