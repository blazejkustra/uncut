//! Which build this is. A release names its version when it is built, and the version its channel.

/// The one of the release, or of the sources.
pub const VERSION: &str = match option_env!("UNCUT_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Stable,
    Nightly,
    /// A build that nobody released. It keeps away from the data of those that were.
    Local,
}

impl Channel {
    /// Of this build.
    pub fn own() -> Self {
        option_env!("UNCUT_VERSION").map_or(Self::Local, Self::of)
    }

    /// Such as 0.0.4, 0.0.5-nightly.20261024.12 or 0.0.4-local.
    pub fn of(version: &str) -> Self {
        let Some((base, rest)) = version.split_once('-') else {
            return Self::Stable;
        };
        let is_number = |text: &str| !text.is_empty() && text.bytes().all(|it| it.is_ascii_digit());
        let nightly = rest
            .strip_prefix("nightly.")
            .and_then(|it| it.split_once('.'));
        let is_nightly = nightly
            .is_some_and(|(day, run)| day.len() == 8 && is_number(day) && is_number(run))
            && base.split('.').count() == 3
            && base.split('.').all(is_number);
        if is_nightly {
            Self::Nightly
        } else {
            Self::Local
        }
    }

    /// The name of the app.
    pub fn product(self) -> &'static str {
        match self {
            Self::Stable => "Uncut",
            Self::Nightly => "Uncut Nightly",
            Self::Local => "Uncut Local",
        }
    }

    pub fn bundle_id(self) -> &'static str {
        match self {
            Self::Stable => "com.blazejkustra.uncut",
            Self::Nightly => "com.blazejkustra.uncut.nightly",
            Self::Local => "com.blazejkustra.uncut.local",
        }
    }

    /// The folder for its data in the user's Application Support.
    pub fn data_folder(self) -> &'static str {
        match self {
            Self::Stable | Self::Nightly => self.product(),
            Self::Local => "Uncut Native Dev",
        }
    }

    /// The list of its releases, beside the files of a release.
    pub fn feed(self) -> Option<&'static str> {
        match self {
            Self::Stable => Some("stable-appcast.xml"),
            Self::Nightly => Some("nightly-appcast.xml"),
            Self::Local => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_names_the_channel() {
        assert_eq!(Channel::of("0.0.4"), Channel::Stable);
        assert_eq!(Channel::of("0.0.5-nightly.20261024.12"), Channel::Nightly);
        for other in [
            "0.0.4-local",
            "0.0.5-nightly.2026.1",
            "0.5-nightly.20261024.1",
        ] {
            assert_eq!(Channel::of(other), Channel::Local, "{other}");
        }
    }
}
