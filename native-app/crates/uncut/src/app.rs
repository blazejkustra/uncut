use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use clap::Parser;
use uncut_ui::Options;

use crate::mock::{self, Start};

/// Until the service layer is connected, the app works with projects of its own that it keeps in
/// memory.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    /// The project to start with: film or large.
    #[arg(long)]
    sample: Option<String>,
    /// The size of the first window, as 1440x900.
    #[arg(long, value_parser = size)]
    size: Option<(f32, f32)>,
    /// Stays in the background and takes orders on this socket.
    #[cfg(feature = "driver")]
    #[arg(long)]
    driver: Option<PathBuf>,
}

fn size(text: &str) -> Result<(f32, f32), String> {
    let sides = text
        .split_once('x')
        .ok_or("two numbers with an x between")?;
    let side = |text: &str| text.parse::<f32>().map_err(|error| error.to_string());
    Ok((side(sides.0)?, side(sides.1)?))
}

const WELCOME: (f32, f32) = (1000.0, 720.0);
const EDITOR: (f32, f32) = (1440.0, 900.0);

pub fn main() {
    let arguments = Arguments::parse();
    let start = match arguments.sample.as_deref() {
        None => Start::Welcome,
        Some("large") => Start::Large,
        Some(_) => Start::Film,
    };
    let usual = if start == Start::Welcome {
        WELCOME
    } else {
        EDITOR
    };
    #[cfg(feature = "driver")]
    let is_driven = arguments.driver.is_some();
    #[cfg(not(feature = "driver"))]
    let is_driven = false;
    let start = Cell::new(start);
    let connect = move || {
        if is_driven {
            uncut_mac::window::stay_in_background();
        }
        mock::connect(start.replace(Start::Welcome))
    };
    uncut_mac::window::draw_text_as_designed();
    uncut_ui::run(Options {
        connect: Rc::new(connect),
        size: arguments.size.unwrap_or(usual),
        #[cfg(feature = "driver")]
        driver: arguments.driver,
    });
}
