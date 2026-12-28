use std::collections::BTreeSet;
#[cfg(target_os = "macos")]
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Write};
#[cfg(not(target_os = "macos"))]
use std::os::fd::AsRawFd;
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use rustix::io::Errno;
use rustix::process::{Pid, geteuid, test_kill_process};
use serde_json::{Value, json};
use uncut_model::FolderId;
use uuid::Uuid;

const POLL: Duration = Duration::from_millis(15);
const PATIENCE: Duration = Duration::from_secs(10);
/// Past this age, a living owner's start time is checked: its number may be a later process's.
const LONG_HOLD: Duration = Duration::from_secs(10);
/// The owner of a lock without a readable owner died while writing it.
const UNREADABLE: Duration = Duration::from_secs(1);

/// The first process of the computer. It is as old as the last start.
const FIRST: u32 = 1;
/// Another user of this computer sees whose lock it is too.
const MODE: u32 = 0o644;

static ASIDE: AtomicU64 = AtomicU64::new(0);
/// The texts of the locks that this process holds or is about to take. A lock with its number and
/// another text came back with a backup, or is of an earlier process.
static OWN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

#[derive(Debug)]
struct Owner {
    text: String,
}

impl Owner {
    fn new(folder: Option<&Path>, gives_way: bool) -> Self {
        let text = owner_text(folder, gives_way);
        Self::all().insert(text.clone());
        Self { text }
    }

    fn all() -> MutexGuard<'static, BTreeSet<String>> {
        OWN.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        Self::all().remove(&self.text);
    }
}

/// `<file>.lock`, which every process that shares the file respects. It names its owner's process,
/// and is removed when dropped, unless someone else holds it by then.
#[derive(Debug)]
pub struct FileLock {
    file: PathBuf,
    owner: Owner,
    gives_way: bool,
    /// Leads to the lock when its folder was renamed.
    folder: Option<File>,
}

impl FileLock {
    /// Takes the lock, or gives None at once when a living process holds it. A lock made for
    /// another folder came along with a copy of this one, and holds nothing here.
    pub fn try_take(file: &Path) -> io::Result<Option<Self>> {
        Self::try_take_to_lend(file, false)
    }

    /// The same, and the lock says whether its owner gives way to others.
    pub(crate) fn try_take_to_lend(file: &Path, gives_way: bool) -> io::Result<Option<Self>> {
        let path = lock_path(file);
        let folder = parent_of(&path)?;
        fs::create_dir_all(folder)?;
        let here = FolderId::of(folder)?;
        let own_folder = File::open(folder)?;
        let lock = Self {
            file: file.to_path_buf(),
            owner: Owner::new(Some(&fs::canonicalize(folder)?), gives_way),
            gives_way,
            folder: Some(own_folder),
        };
        if create(&path, &lock.owner.text)? {
            return Ok(Some(lock));
        }
        break_lock(&path, |held| !held.is_of(here) || held.is_stale())?;
        Ok(create(&path, &lock.owner.text)?.then_some(lock))
    }

    /// Takes the lock again when its file went away. False when somebody else has it by now.
    pub(crate) fn hold_on(&mut self) -> bool {
        let there = fs::read_to_string(lock_path(&self.file)).ok();
        if there.as_ref() == Some(&self.owner.text) {
            return true;
        }
        match Self::try_take_to_lend(&self.file, self.gives_way) {
            Ok(Some(lock)) => {
                *self = lock;
                true
            }
            Ok(None) => false,
            Err(_) => true,
        }
    }

    /// Takes the lock, waiting for a living owner. None after 10 seconds, or where no lock can be
    /// made: the caller goes ahead without it, since writes replace files whole.
    pub fn wait(file: &Path) -> Option<Self> {
        Self::wait_for(file, PATIENCE).ok().flatten()
    }

    fn wait_for(file: &Path, patience: Duration) -> io::Result<Option<Self>> {
        let path = lock_path(file);
        let lock = Self {
            file: file.to_path_buf(),
            owner: Owner::new(None, false),
            gives_way: false,
            folder: None,
        };
        let started = Instant::now();
        fs::create_dir_all(parent_of(&path)?)?;
        while !create(&path, &lock.owner.text)? {
            if started.elapsed() >= patience {
                return Ok(None);
            }
            match Held::read(&path) {
                Some(held) if held.is_stale() => break_lock(&path, Held::is_stale)?,
                _ => thread::sleep(POLL),
            }
        }
        Ok(Some(lock))
    }

    /// The living process that holds the file's lock.
    pub fn holder(file: &Path) -> Option<u32> {
        Self::held(file)?.pid
    }

    pub(crate) fn held(file: &Path) -> Option<Held> {
        let path = lock_path(file);
        let here = FolderId::of(path.parent()?).ok()?;
        Held::read(&path).filter(|held| held.is_of(here) && !held.is_stale())
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let folder = self.folder.as_ref().and_then(path_now);
        let known = lock_path(&self.file);
        let name = known.file_name().unwrap_or_default();
        let path = folder.map(|folder| folder.join(name));
        remove_if_same(path.as_ref().unwrap_or(&known), Some(&self.owner.text));
    }
}

pub(crate) struct Held {
    /// None when it isn't for this user to read.
    text: Option<String>,
    pub pid: Option<u32>,
    folder: Option<PathBuf>,
    /// Older versions and the TypeScript app don't write it.
    folder_id: Option<FolderId>,
    gives_way: bool,
    made: SystemTime,
}

impl Held {
    pub fn read(path: &Path) -> Option<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == ErrorKind::PermissionDenied => read_own(path),
            Err(_) => return None,
        };
        let made = fs::metadata(path).ok()?.modified().ok()?;
        let owner = text.as_ref().map(|text| serde_json::from_str(text));
        let owner: Value = owner.and_then(Result::ok).unwrap_or_default();
        let pid = if owner.is_number() {
            &owner
        } else {
            &owner["pid"]
        };
        Some(Self {
            pid: pid
                .as_u64()
                .and_then(|pid| u32::try_from(pid).ok())
                .filter(|pid| *pid > 0),
            folder: owner["folder"].as_str().map(PathBuf::from),
            folder_id: owner["folderId"].as_str().and_then(FolderId::parse),
            gives_way: owner["givesWay"] == true,
            text,
            made,
        })
    }

    /// False when it came along with a copy of the folder it was made in.
    fn is_of(&self, here: FolderId) -> bool {
        let Some(folder) = &self.folder else {
            return true;
        };
        match self.folder_id {
            Some(own) if own == here => return true,
            Some(own) if own.is_beside(here) => return false,
            _ => {}
        }
        match FolderId::of(folder) {
            Ok(there) => there == here,
            Err(_) => self.folder_id.is_none(),
        }
    }

    /// Whether another program has it that lets go when it is asked to.
    pub fn is_lent(&self) -> bool {
        self.gives_way && self.pid != Some(std::process::id())
    }

    pub fn age(&self) -> Duration {
        self.made.elapsed().unwrap_or_default()
    }

    pub fn is_stale(&self) -> bool {
        let age = self.age();
        let Some(text) = &self.text else {
            return started_after(FIRST, self.made);
        };
        let Some(pid) = self.pid else {
            return age > UNREADABLE;
        };
        if pid == std::process::id() {
            return !Owner::all().contains(text);
        }
        if !is_alive(pid) {
            return true;
        }
        age >= LONG_HOLD && started_after(pid, self.made)
    }
}

/// A file of this user that says nobody may read it.
fn read_own(path: &Path) -> Option<String> {
    let owner = fs::metadata(path).ok()?.uid();
    if owner == geteuid().as_raw() {
        fs::set_permissions(path, Permissions::from_mode(MODE)).ok()?;
    }
    fs::read_to_string(path).ok()
}

fn is_alive(pid: u32) -> bool {
    let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return false;
    };
    !matches!(test_kill_process(pid), Err(error) if error != Errno::PERM)
}

/// Whether a process started after a lock was made. An unknown start time counts as no.
fn started_after(pid: u32, made: SystemTime) -> bool {
    let tolerance = Duration::from_secs(2);
    running_time(pid)
        .and_then(|running| SystemTime::now().checked_sub(running))
        .is_some_and(|started| started > made + tolerance)
}

fn running_time(pid: u32) -> Option<Duration> {
    let output = Command::new("ps")
        .args(["-o", "etime=", "-p", &pid.to_string()])
        .env_clear()
        .output()
        .ok()?;
    parse_elapsed(std::str::from_utf8(&output.stdout).ok()?.trim())
}

/// `[[days-]hours:]minutes:seconds`, as ps writes it.
fn parse_elapsed(text: &str) -> Option<Duration> {
    let (days, clock) = text.split_once('-').unwrap_or(("0", text));
    let seconds = clock.split(':').try_fold(0, |total, part| {
        part.parse::<u64>().ok().map(|part| total * 60 + part)
    })?;
    Some(Duration::from_secs(
        days.parse::<u64>().ok()? * 86_400 + seconds,
    ))
}

fn lock_path(file: &Path) -> PathBuf {
    let mut path = file.as_os_str().to_os_string();
    path.push(".lock");
    path.into()
}

fn parent_of(path: &Path) -> io::Result<&Path> {
    path.parent().ok_or_else(|| ErrorKind::InvalidInput.into())
}

/// Where an open folder is by now.
#[cfg(target_os = "macos")]
fn path_now(folder: &File) -> Option<PathBuf> {
    let path = rustix::fs::getpath(folder).ok()?;
    Some(OsString::from_vec(path.into_bytes()).into())
}

#[cfg(not(target_os = "macos"))]
fn path_now(folder: &File) -> Option<PathBuf> {
    fs::read_link(format!("/proc/self/fd/{}", folder.as_raw_fd())).ok()
}

pub(crate) fn owner_text(folder: Option<&Path>, gives_way: bool) -> String {
    let mut owner = json!({
        "pid": std::process::id(),
        "token": Uuid::new_v4().simple().to_string(),
    });
    if let Some(folder) = folder {
        owner["folder"] = folder.to_string_lossy().into();
        if let Ok(id) = FolderId::of(folder) {
            owner["folderId"] = id.to_string().into();
        }
    }
    if gives_way {
        owner["givesWay"] = true.into();
    }
    owner.to_string()
}

/// False when the file is already there.
fn create(path: &Path, text: &str) -> io::Result<bool> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(MODE)
        .open(path);
    match file {
        Ok(mut file) => file.write_all(text.as_bytes()).map(|()| true),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

/// Removes a file that still holds the text. One that changed in the meantime is put back.
pub(crate) fn remove_if_same(path: &Path, text: Option<&str>) {
    let is_same = |path: &Path| fs::read_to_string(path).ok().as_deref() == text;
    if !is_same(path) {
        return;
    }
    let mut aside = path.as_os_str().to_os_string();
    let turn = ASIDE.fetch_add(1, Ordering::Relaxed) + 1;
    aside.push(format!(".aside-{}-{turn}", std::process::id()));
    let aside = PathBuf::from(aside);
    if fs::rename(path, &aside).is_err() {
        return;
    }
    if !is_same(&aside) {
        let _ = fs::hard_link(&aside, path);
    }
    let _ = fs::remove_file(&aside);
}

/// Removes a lock that holds nothing. One process breaks at a time and judges the lock again, so
/// that two waiting processes never both take it.
fn break_lock(lock: &Path, holds_nothing: impl Fn(&Held) -> bool) -> io::Result<()> {
    let mut guard = lock.as_os_str().to_os_string();
    guard.push(".break");
    let guard = PathBuf::from(guard);
    let owner = Owner::new(None, false);
    if create(&guard, &owner.text)? {
        remove_if(lock, holds_nothing);
        remove_if_same(&guard, Some(&owner.text));
    } else {
        remove_if(&guard, Held::is_stale);
    }
    Ok(())
}

fn remove_if(path: &Path, holds_nothing: impl Fn(&Held) -> bool) {
    if let Some(held) = Held::read(path).filter(holds_nothing) {
        remove_if_same(path, held.text.as_deref());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    const DEAD: &str = r#"{"pid":999999,"token":"gone"}"#;

    fn age(path: &Path, age: Duration) {
        let file = OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - age).unwrap();
    }

    fn files_in(folder: &Path) -> Vec<String> {
        fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn a_living_owner_is_waited_for_and_a_dead_one_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("recents.json");
        fs::write(lock_path(&file), "999999").unwrap();
        let lock = FileLock::wait(&file).unwrap();
        assert_eq!(FileLock::holder(&file), Some(std::process::id()));
        assert!(
            FileLock::wait_for(&file, Duration::from_millis(100))
                .unwrap()
                .is_none()
        );
        drop(lock);
        assert!(files_in(folder.path()).is_empty());
    }

    #[test]
    fn waiters_on_a_dead_owner_take_turns() {
        for _ in 0..50 {
            let folder = tempfile::tempdir().unwrap();
            let file = folder.path().join("settings.json");
            fs::write(lock_path(&file), DEAD).unwrap();
            let holders = AtomicUsize::new(0);
            thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| {
                        let _lock = FileLock::wait(&file).unwrap();
                        assert_eq!(holders.fetch_add(1, Ordering::SeqCst), 0);
                        thread::sleep(Duration::from_millis(2));
                        holders.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            });
            assert!(files_in(folder.path()).is_empty());
        }
    }

    #[test]
    fn a_dropped_lock_leaves_anothers_alone() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("recents.json");
        let lock = FileLock::wait(&file).unwrap();
        fs::write(lock_path(&file), DEAD).unwrap();
        drop(lock);
        assert_eq!(fs::read_to_string(lock_path(&file)).unwrap(), DEAD);
    }

    #[test]
    fn an_old_lock_holds_while_its_owner_is_older() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("open");
        let lock = lock_path(&file);
        fs::write(&lock, r#"{"pid":1,"token":"launchd"}"#).unwrap();
        age(&lock, Duration::from_secs(60));
        assert!(FileLock::try_take(&file).unwrap().is_none());

        let me = std::process::id();
        fs::write(&lock, format!(r#"{{"pid":{me},"token":"earlier"}}"#)).unwrap();
        age(&lock, Duration::from_secs(86_400));
        assert!(FileLock::try_take(&file).unwrap().is_some());
    }

    #[test]
    fn a_copied_lock_holds_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let [original, copy] = ["original", "copy"].map(|name| folder.path().join(name));
        fs::create_dir(&copy).unwrap();
        let _held = FileLock::try_take(&original.join("open")).unwrap().unwrap();
        let of_original = fs::read_to_string(original.join("open.lock")).unwrap();
        let of_older_version = json!({ "pid": 1, "token": "older", "folder": original });
        for copied in [of_original, of_older_version.to_string()] {
            fs::write(copy.join("open.lock"), copied).unwrap();
            let lock = FileLock::try_take(&copy.join("open")).unwrap();
            assert!(lock.is_some());
            assert!(FileLock::try_take(&copy.join("open")).unwrap().is_none());
        }
    }

    #[test]
    fn a_lock_holds_its_folder_under_every_path() {
        let place = tempfile::tempdir().unwrap();
        let [folder, renamed] = ["film", "renamed"].map(|name| place.path().join(name));
        let lock = FileLock::try_take(&folder.join("open")).unwrap().unwrap();
        fs::rename(&folder, &renamed).unwrap();
        assert!(FileLock::try_take(&renamed.join("open")).unwrap().is_none());
        drop(lock);
        assert!(files_in(&renamed).is_empty());

        let of_older_version = json!({ "pid": 1, "token": "older", "folder": folder });
        fs::write(renamed.join("open.lock"), of_older_version.to_string()).unwrap();
        assert!(FileLock::try_take(&renamed.join("open")).unwrap().is_none());
    }

    #[test]
    fn a_lock_that_came_back_from_a_backup_holds_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("open");
        let lock = FileLock::try_take(&file).unwrap().unwrap();
        let of_this_process = fs::read_to_string(lock_path(&file)).unwrap();
        drop(lock);
        fs::write(lock_path(&file), of_this_process).unwrap();
        drop(FileLock::try_take(&file).unwrap().unwrap());

        let here = FolderId::of(folder.path()).unwrap().to_string();
        let (device, inode) = here.split_once(':').unwrap();
        let of_another = |id: String| {
            let lock =
                json!({ "pid": 1, "token": "init", "folder": folder.path(), "folderId": id });
            fs::write(lock_path(&file), lock.to_string()).unwrap();
            FileLock::try_take(&file).unwrap()
        };
        assert!(of_another(format!("{device}:{inode}")).is_none());
        assert!(of_another(format!("{device}9:{inode}")).is_none());
        assert!(of_another(format!("{device}:{inode}9")).is_some());
    }

    #[test]
    fn a_lock_that_nobody_here_can_read_holds_while_its_owner_may_live() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("open");
        let close = |text: &str| {
            fs::write(lock_path(&file), text).unwrap();
            fs::set_permissions(lock_path(&file), Permissions::from_mode(0o000)).unwrap();
        };
        close(r#"{"pid":1,"token":"init"}"#);
        assert!(FileLock::try_take(&file).unwrap().is_none());
        fs::remove_file(lock_path(&file)).unwrap();
        close(DEAD);
        assert!(FileLock::try_take(&file).unwrap().is_some());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_lock_holds_its_folder_under_the_path_of_its_volume() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let of_volume = Path::new("/System/Volumes/Data").join(folder.strip_prefix("/").unwrap());
        let _lock = FileLock::try_take(&folder.join("open")).unwrap().unwrap();
        assert!(of_volume.join("open.lock").exists());
        assert!(
            FileLock::try_take(&of_volume.join("open"))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_half_written_lock_is_given_a_second() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("open");
        fs::write(lock_path(&file), "{\"pi").unwrap();
        assert!(FileLock::try_take(&file).unwrap().is_none());
        age(&lock_path(&file), Duration::from_secs(2));
        assert!(FileLock::try_take(&file).unwrap().is_some());
    }

    #[test]
    fn elapsed_times_of_ps() {
        let seconds = |text| parse_elapsed(text).map(|elapsed| elapsed.as_secs());
        assert_eq!(seconds("00:07"), Some(7));
        assert_eq!(seconds("1:02:03"), Some(3723));
        assert_eq!(seconds("29-15:49:00"), Some(2_562_540));
        assert_eq!(seconds(""), None);
    }
}
