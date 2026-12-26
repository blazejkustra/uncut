use uncut_scene::Color;

const HELP: &str = "use \"#rgb\", \"#rrggbb\", \"#rrggbbaa\", \"rgb(0 0 0 / 40%)\", \"white\", \
                    \"black\" or \"transparent\"";

/// The colours a script can name.
pub fn parse_color(text: &str) -> Result<Color, String> {
    let known = match text {
        "white" => Some(Color([1.0; 4])),
        "black" => Some(Color([0.0, 0.0, 0.0, 1.0])),
        "transparent" => Some(Color::TRANSPARENT),
        _ => text
            .strip_prefix('#')
            .map_or_else(|| in_numbers(text), in_digits),
    };
    known.ok_or_else(|| format!("{text:?} isn't a colour: {HELP}"))
}

fn in_digits(hex: &str) -> Option<Color> {
    let digits: Vec<u32> = hex.chars().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
    let channels: Vec<u32> = match digits.len() {
        3 | 4 => digits.iter().map(|digit| digit * 17).collect(),
        6 | 8 => digits
            .chunks(2)
            .map(|pair| pair[0] * 16 + pair[1])
            .collect(),
        _ => return None,
    };
    let mut color = [1.0; 4];
    for (own, channel) in color.iter_mut().zip(channels) {
        *own = channel as f32 / 255.0;
    }
    Some(Color(color))
}

fn in_numbers(text: &str) -> Option<Color> {
    let inner = text
        .strip_prefix("rgba(")
        .or_else(|| text.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts: Vec<&str> = inner
        .split([',', ' ', '/'])
        .filter(|part| !part.is_empty())
        .collect();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let mut color = [1.0; 4];
    for (own, part) in color.iter_mut().zip(&parts[..3]) {
        *own = (part.parse::<f32>().ok()? / 255.0).clamp(0.0, 1.0);
    }
    if let Some(alpha) = parts.get(3) {
        let share = match alpha.strip_suffix('%') {
            Some(percent) => percent.parse::<f32>().ok()? / 100.0,
            None => alpha.parse().ok()?,
        };
        color[3] = share.clamp(0.0, 1.0);
    }
    color
        .iter()
        .all(|own| own.is_finite())
        .then_some(Color(color))
}

/// Between two colours, as scripts write them.
pub(crate) fn mixed(from: &str, to: &str, share: f64) -> Result<String, String> {
    let (Color(from), Color(to)) = (parse_color(from)?, parse_color(to)?);
    let share = share.clamp(0.0, 1.0);
    let mut text = String::from("#");
    for (from, to) in from.into_iter().zip(to) {
        let value = uncut_maths::mix(from.into(), to.into(), share);
        text.push_str(&format!("{:02x}", (value * 255.0).round() as u8));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_read_in_every_form() {
        let grey = Color([0.0, 0.0, 0.0, 0.4]);
        for text in [
            "#00000066",
            "#0006",
            "rgb(0 0 0 / 40%)",
            "rgba(0, 0, 0, 0.4)",
        ] {
            assert_eq!(parse_color(text), Ok(grey), "{text}");
        }
        assert_eq!(parse_color("#fff"), parse_color("white"));
        for text in [
            "",
            "#",
            "#12345",
            "red",
            "rgb(1 2)",
            "rgb(a b c)",
            "rgb(0 0 0",
        ] {
            assert!(parse_color(text).is_err(), "{text}");
        }
    }

    #[test]
    fn colours_mix_channel_by_channel() {
        assert_eq!(mixed("#000000", "#ffffff", 0.5).as_deref(), Ok("#808080ff"));
        assert_eq!(
            mixed("#f00", "transparent", 2.0).as_deref(),
            Ok("#00000000")
        );
        assert!(mixed("Hello", "#fff", 0.5).is_err());
    }
}
