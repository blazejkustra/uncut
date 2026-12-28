//! What a check found.

use anyhow::bail;

#[derive(Default)]
pub struct Report {
    problems: usize,
}

impl Report {
    pub fn note(&mut self, what: &str, found: anyhow::Result<()>) {
        match found {
            Ok(()) => println!("  ok     {what}"),
            Err(error) => {
                self.problems += 1;
                println!("  WRONG  {what}: {error:#}");
            }
        }
    }

    pub fn end(self) -> anyhow::Result<()> {
        match self.problems {
            0 => Ok(()),
            1 => bail!("1 thing is wrong"),
            many => bail!("{many} things are wrong"),
        }
    }
}

pub fn same(what: &str, found: &str, expected: &str) -> anyhow::Result<()> {
    if found != expected {
        bail!("{what} is {found:?} and should be {expected:?}");
    }
    Ok(())
}
