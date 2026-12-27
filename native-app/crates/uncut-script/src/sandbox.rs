//! The engine that scripts run in. It has no clock, no network and no files but those of
//! `graphics/`, and it ends when it takes too much time or memory.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use rquickjs::context::intrinsic;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{CaughtError, Context, Ctx, Error, Module, Runtime};
use rustix::time::{ClockId, clock_gettime};

use crate::folder::Folder;

pub(crate) const LIBRARY: &str = "uncut";
const LIBRARY_SOURCE: &str = concat!(
    include_str!("library/uncut.js"),
    include_str!("library/icons.js"),
    include_str!("library/ui.js"),
);
const LOCKDOWN: &str = include_str!("library/lockdown.js");
const MOST_MEMORY: usize = 64 * 1024 * 1024;
const LARGEST_STACK: usize = 1024 * 1024;
const COLLECT_AFTER: usize = 16 * 1024 * 1024;

type Parts = (
    intrinsic::Eval,
    intrinsic::RegExpCompiler,
    intrinsic::RegExp,
    intrinsic::Json,
    intrinsic::MapSet,
    intrinsic::TypedArrays,
    intrinsic::Promise,
);

pub(crate) struct Sandbox {
    pub context: Context,
    _runtime: Runtime,
    ends: Rc<Cell<Option<Duration>>>,
}

impl Sandbox {
    pub fn new(folder: &Folder) -> rquickjs::Result<Self> {
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(MOST_MEMORY);
        runtime.set_max_stack_size(LARGEST_STACK);
        runtime.set_gc_threshold(COLLECT_AFTER);
        runtime.set_loader(Imports(folder.clone()), Imports(folder.clone()));
        let ends = Rc::new(Cell::new(None::<Duration>));
        let watched = Rc::clone(&ends);
        let is_over = move || watched.get().is_some_and(|end| worked() > end);
        runtime.set_interrupt_handler(Some(Box::new(is_over)));
        Ok(Self {
            context: Context::custom::<Parts>(&runtime)?,
            _runtime: runtime,
            ends,
        })
    }

    /// Runs something that is stopped when it works longer.
    pub fn within<T>(
        &self,
        most: Duration,
        run: impl FnOnce(&Ctx) -> Result<T, String>,
    ) -> Result<T, String> {
        let end = worked() + most;
        self.ends.set(Some(end));
        let done = self.context.with(|ctx| run(&ctx));
        self.ends.set(None);
        done.map_err(|message| {
            if worked() > end {
                format!("took longer than {} ms and was stopped", most.as_millis())
            } else {
                message
            }
        })
    }
}

/// The processor time of this thread. A script waits for nothing, so more than this passes only while
/// the machine is busy with other programs, and that is no fault of the script.
fn worked() -> Duration {
    let time = clock_gettime(ClockId::ThreadCPUTime);
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

/// Takes away what a script could use to be different every time. The library goes first, before
/// any script could change what it is made of.
pub(crate) fn prepare(ctx: &Ctx) -> rquickjs::Result<()> {
    ctx.eval::<(), _>(LOCKDOWN)?;
    let (_, done) = Module::declare(ctx.clone(), LIBRARY, LIBRARY_SOURCE)?.eval()?;
    done.finish()
}

struct Imports(Folder);

impl Resolver for Imports {
    fn resolve<'js>(
        &mut self,
        _: &Ctx<'js>,
        base: &str,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        if name == LIBRARY {
            return Ok(name.to_owned());
        }
        let refuse = |message: String| Err(Error::new_resolving_message(base, name, message));
        match name.strip_prefix("./") {
            Some(file) if file.ends_with(".js") => match self.0.path(file) {
                Ok(_) => Ok(file.to_owned()),
                Err(message) => refuse(message),
            },
            _ => refuse(
                "a script can import \"uncut\" and \"./file.js\" beside it in graphics/".to_owned(),
            ),
        }
    }
}

impl Loader for Imports {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        let source = self
            .0
            .script(name)
            .map_err(|message| Error::new_loading_message(name, message))?;
        Module::declare(ctx.clone(), name, source.as_bytes())
    }
}

/// What went wrong and in which line of the author's own file.
pub(crate) fn explained(error: CaughtError) -> String {
    match error {
        CaughtError::Exception(exception) => {
            let message = exception.message().unwrap_or_default();
            let stack = exception.stack().unwrap_or_default();
            match stack.lines().find_map(place) {
                Some(place) => format!("{message} ({place})"),
                None => message,
            }
        }
        // What QuickJS throws when there is no room left for an Error.
        CaughtError::Value(value) if value.is_null() => {
            format!("out of memory: a script can use {} MB", MOST_MEMORY >> 20)
        }
        CaughtError::Value(value) => {
            let text = value.as_string().and_then(|text| text.to_string().ok());
            text.unwrap_or_else(|| "the script threw something that isn't an Error".to_owned())
        }
        CaughtError::Error(Error::Resolving { name, message, .. }) => {
            format!("can't import {name:?}: {}", message.unwrap_or_default())
        }
        CaughtError::Error(Error::Loading { name, message }) => {
            format!("can't import {name:?}: {}", message.unwrap_or_default())
        }
        CaughtError::Error(Error::WouldBlock) => {
            "the script waits for something: await isn't available here".to_owned()
        }
        CaughtError::Error(error) => error.to_string(),
    }
}

/// `at render (title.js:12:5)` as `title.js line 12`.
fn place(line: &str) -> Option<String> {
    let start = line.rfind(['(', ' ']).map_or(0, |at| at + 1);
    let spot = line[start..].trim_end_matches(')');
    let mut parts = spot.rsplitn(3, ':');
    let (_column, line, file) = (parts.next()?, parts.next()?, parts.next()?);
    let is_line = line.bytes().all(|byte| byte.is_ascii_digit());
    (is_line && file.ends_with(".js")).then(|| format!("{file} line {line}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stack_line_names_the_place() {
        let known = |line| place(line);
        assert_eq!(
            known("    at render (title.js:12:5)").as_deref(),
            Some("title.js line 12")
        );
        assert_eq!(
            known("    at my card.js:3:1").as_deref(),
            Some("card.js line 3")
        );
        assert_eq!(known("    at map (native)"), None);
        assert_eq!(known("    at mix (uncut:90:3)"), None);
    }

    #[test]
    fn only_work_of_the_script_counts() {
        let sandbox = Sandbox::new(&Folder::new(std::path::PathBuf::new())).unwrap();
        let most = Duration::from_millis(50);
        let after_a_pause = |source: &'static str| {
            sandbox.within(most, |ctx| {
                std::thread::sleep(most * 2);
                ctx.eval::<i32, _>(source)
                    .map_err(|error| error.to_string())
            })
        };
        let some = "let sum = 0; for (let i = 0; i < 30000; i++) sum += 1; sum";
        assert_eq!(after_a_pause(some), Ok(30000));
        let endless = after_a_pause("while (true) {}").unwrap_err();
        assert_eq!(endless, "took longer than 50 ms and was stopped");
    }
}
