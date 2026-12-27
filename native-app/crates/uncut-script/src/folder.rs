use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io::Read as _;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

pub const MAX_SCRIPT_BYTES: u64 = 256 * 1024;
const MAX_IMPORT_BYTES: u64 = 1024 * 1024;
const MAX_DRAWING_BYTES: u64 = 4 * 1024 * 1024;

/// A project's `graphics/` folder: all that a script can read. Every file is read once at most, so a
/// script sees one state of the folder for as long as it lives.
#[derive(Clone)]
pub struct Folder {
    root: PathBuf,
    read: Rc<RefCell<HashMap<String, Arc<str>>>>,
    imported: Rc<RefCell<u64>>,
}

impl Folder {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            read: Rc::default(),
            imported: Rc::default(),
        }
    }

    /// The files that were read from it.
    pub fn files(&self) -> Vec<PathBuf> {
        let read = self.read.borrow();
        read.keys().map(|name| self.root.join(name)).collect()
    }

    pub(crate) fn script(&self, name: &str) -> Result<Arc<str>, String> {
        if let Some(known) = self.read.borrow().get(name) {
            return Ok(Arc::clone(known));
        }
        let source = self.text(name, MAX_SCRIPT_BYTES)?;
        let mut imported = self.imported.borrow_mut();
        *imported += source.len() as u64;
        if *imported > MAX_IMPORT_BYTES {
            return Err("the script and its imports are over 1 MB together".to_owned());
        }
        Ok(source)
    }

    pub(crate) fn drawing(&self, name: &str) -> Result<Arc<str>, String> {
        self.text(name, MAX_DRAWING_BYTES)
    }

    fn text(&self, name: &str, most: u64) -> Result<Arc<str>, String> {
        if let Some(known) = self.read.borrow().get(name) {
            return Ok(Arc::clone(known));
        }
        let path = self.path(name)?;
        let unreadable = |error: std::io::Error| format!("{name} can't be read: {error}");
        let file = fs::File::open(path).map_err(unreadable)?;
        let mut text = String::new();
        file.take(most + 1)
            .read_to_string(&mut text)
            .map_err(unreadable)?;
        if text.len() as u64 > most {
            return Err(format!("{name} is over {} KB", most / 1024));
        }
        let text: Arc<str> = text.into();
        let mut read = self.read.borrow_mut();
        read.insert(name.to_owned(), Arc::clone(&text));
        Ok(text)
    }

    /// The file's canonical path. It lies in the folder itself, and no part of it is a link.
    pub(crate) fn path(&self, name: &str) -> Result<PathBuf, String> {
        if !is_plain_name(name) {
            return Err(format!(
                "{name:?} isn't a file of graphics/: name one that lies in the folder itself"
            ));
        }
        let missing = |_| format!("{name} isn't in graphics/");
        let path = self.root.join(name);
        let found = path.symlink_metadata().map_err(missing)?;
        if found.is_symlink() || self.is_link() {
            return Err(format!("{name} is a link, and graphics/ takes files only"));
        }
        if !found.is_file() {
            return Err(format!("{name} isn't a file"));
        }
        let root = self.root.canonicalize().map_err(missing)?;
        let real = path.canonicalize().map_err(missing)?;
        if real.parent() == Some(&root) {
            Ok(real)
        } else {
            Err(format!("{name} lies outside graphics/"))
        }
    }

    fn is_link(&self) -> bool {
        self.root
            .symlink_metadata()
            .is_ok_and(|found| found.is_symlink())
    }
}

fn is_plain_name(name: &str) -> bool {
    let is_plain = |c: char| !c.is_control() && !matches!(c, '/' | '\\' | ':');
    !name.is_empty() && name.len() <= 255 && !name.starts_with('.') && name.chars().all(is_plain)
}
