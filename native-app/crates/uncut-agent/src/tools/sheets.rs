//! Sheets of frames: which frames, how they lie on one picture, and how their times are written.

use uncut_compat::number::round;

use crate::hosts::Grid;

pub(super) const MOST_CELLS: i64 = 60;
pub(super) const USUAL_CELLS: i64 = 24;
/// The model scales larger pictures down.
const LONGEST_EDGE: i64 = 1568;
const MOST_PIXELS: i64 = 1_150_000;
const NARROWEST_CELL: i64 = 80;
const WIDEST_CELL: i64 = 320;
const WIDEST_FRAME: i64 = 768;
const CAPTION: i64 = Grid::CAPTION as i64;
const GAP: i64 = Grid::GAP as i64;

/// Frames of [start, end): each `every` frames, or `most` of them spread evenly.
pub(super) fn frames_of(
    start: i64,
    end: i64,
    every: Option<i64>,
    most: i64,
) -> Result<Vec<i64>, String> {
    let length = end - start;
    if length <= 0 {
        return Err(format!("The range is empty ({start} to {end})."));
    }
    let Some(every) = every else {
        let count = most.min(length);
        return Ok((0..count)
            .map(|place| start + place * length / count)
            .collect());
    };
    let count = (length - 1) / every + 1;
    if count > most {
        let wider = (length - 1) / most + 1;
        return Err(format!(
            "Every {every} frames over {length} frames is {count} cells; a sheet holds at most {most}. Use every ≥ {wider}, or a shorter range."
        ));
    }
    Ok((0..count).map(|place| start + place * every).collect())
}

fn fit(count: i64, aspect: f64, columns: i64, widest: i64) -> Grid {
    let rows = (count - 1) / columns + 1;
    let by_width = (LONGEST_EDGE - GAP * (columns + 1)) / columns;
    let room = (LONGEST_EDGE - GAP * (rows + 1)) / rows - CAPTION;
    let by_height = (room as f64 * aspect).floor() as i64;
    let width = widest.min(by_width).min(by_height).max(0);
    let height = (round(width as f64 / aspect) as i64).max(1);
    let size = (
        columns * width + GAP * (columns + 1),
        rows * (height + CAPTION) + GAP * (rows + 1),
    );
    Grid {
        columns: columns as u32,
        rows: rows as u32,
        cell: (width as u32, height as u32),
        size: (size.0 as u32, size.1 as u32),
    }
}

/// The columns with the biggest cells, or as many as asked while the cells can still be seen.
pub(super) fn grid_of(count: usize, aspect: f64, asked: Option<i64>) -> Grid {
    let aspect = match aspect.is_finite() && aspect > 0.0 {
        true => aspect,
        false => 16.0 / 9.0,
    };
    let count = (count as i64).max(1);
    let most = count.min(10);
    if let Some(asked) = asked {
        let grid = fit(count, aspect, asked.clamp(1, most), WIDEST_CELL);
        if i64::from(grid.cell.0) >= NARROWEST_CELL {
            return grid;
        }
    }
    let liked = match count {
        ..=4 => count,
        5..=9 => 3,
        10..=16 => 4,
        17..=30 => 5,
        _ => 6,
    };
    let distance = |grid: &Grid| (i64::from(grid.columns) - liked).abs();
    let mut grids = (1..=most).map(|columns| fit(count, aspect, columns, WIDEST_CELL));
    let first = grids
        .next()
        .unwrap_or_else(|| fit(1, aspect, 1, WIDEST_CELL));
    grids.fold(first, |best, grid| {
        let is_better = grid.cell.0 > best.cell.0
            || (grid.cell.0 == best.cell.0 && distance(&grid) < distance(&best));
        if is_better { grid } else { best }
    })
}

/// For frames to look at closely: cells as big as the model still sees at their own size.
pub(super) fn frame_grid(count: usize, aspect: f64) -> Grid {
    let count = (count as i64).max(1);
    let largest = |columns: i64| {
        let mut widest = WIDEST_FRAME;
        while widest > NARROWEST_CELL {
            let grid = fit(count, aspect, columns, widest);
            if i64::from(grid.size.0) * i64::from(grid.size.1) <= MOST_PIXELS {
                return grid;
            }
            widest -= 4;
        }
        fit(count, aspect, columns, NARROWEST_CELL)
    };
    (2..=count).map(largest).fold(largest(1), |best, grid| {
        if grid.cell.0 >= best.cell.0 {
            grid
        } else {
            best
        }
    })
}

/// "1:23.50", and "1:02:03.00" past an hour.
pub(super) fn clock(seconds: f64) -> String {
    let hundredths = round(seconds * 100.0).max(0.0) as i64;
    let (hours, minutes) = (hundredths / 360_000, hundredths % 360_000 / 6000);
    let (whole, rest) = (hundredths % 6000 / 100, hundredths % 100);
    match hours {
        0 => format!("{minutes}:{whole:02}.{rest:02}"),
        _ => format!("{hours}:{minutes:02}:{whole:02}.{rest:02}"),
    }
}

/// When fewer columns were given than asked.
pub(super) fn columns_note(asked: Option<i64>, grid: &Grid) -> Option<String> {
    let asked = asked.filter(|asked| *asked != i64::from(grid.columns))?;
    Some(format!(
        "{asked} columns didn't fit the sheet's size, so it has {}.",
        grid.columns
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_spread_or_counted() {
        assert_eq!(frames_of(10, 20, None, 4).unwrap(), [10, 12, 15, 17]);
        assert_eq!(frames_of(0, 3, None, 24).unwrap(), [0, 1, 2]);
        assert_eq!(frames_of(0, 10, Some(4), 60).unwrap(), [0, 4, 8]);
        assert_eq!(
            frames_of(5, 5, None, 4).unwrap_err(),
            "The range is empty (5 to 5)."
        );
        assert_eq!(
            frames_of(0, 100, Some(1), 60).unwrap_err(),
            "Every 1 frames over 100 frames is 100 cells; a sheet holds at most 60. Use every ≥ 2, or a shorter range."
        );
    }

    #[test]
    fn a_sheet_stays_within_what_the_model_sees() {
        for (count, aspect) in [
            (1, 1.0),
            (24, 16.0 / 9.0),
            (60, 9.0 / 16.0),
            (60, 21.0 / 9.0),
        ] {
            let grid = grid_of(count, aspect, None);
            assert!(grid.size.0 <= 1568 && grid.size.1 <= 1568, "{grid:?}");
            assert!(grid.columns * grid.rows >= count as u32);
            let grid = frame_grid(count.min(12), aspect);
            assert!(grid.size.0 * grid.size.1 <= 1_150_000, "{grid:?}");
        }
    }

    #[test]
    fn times_are_read_like_a_clock() {
        assert_eq!(clock(83.5), "1:23.50");
        assert_eq!(clock(3723.0), "1:02:03.00");
        assert_eq!(clock(-1.0), "0:00.00");
    }
}
