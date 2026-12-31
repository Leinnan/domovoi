//! Closed sets of strings the client core keeps in its own state.
//!
//! Recordings and JSON keep their string spellings. The generated native
//! bindings use the enum's declaration order as a bincode variant index.
//! These client enums map unknown strings to their declared defaults.

use facet::Facet;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

macro_rules! client_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $literal:literal),+ $(,)? } default $default:ident) => {
        $(#[$meta])*
        #[derive(Facet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(C)]
        pub enum $name {
            $($(#[$vmeta])* $variant,)+
        }

        impl Default for $name {
            fn default() -> Self {
                Self::$default
            }
        }

        impl $name {
            /// The wire spelling this value has always had.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $literal,)+
                }
            }

            /// Every value, in the order the generated bindings list them.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                match value {
                    $($literal => Self::$variant,)+
                    _ => Self::default(),
                }
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self::from(value.as_str())
            }
        }

        impl From<&String> for $name {
            fn from(value: &String) -> Self {
                Self::from(value.as_str())
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.as_str() == other
            }
        }

        impl PartialEq<&str> for $name {
            fn eq(&self, other: &&str) -> bool {
                self.as_str() == *other
            }
        }

        impl PartialEq<String> for $name {
            fn eq(&self, other: &String) -> bool {
                self.as_str() == other
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                if serializer.is_human_readable() {
                    serializer.serialize_str(self.as_str())
                } else {
                    // The generated Swift and Kotlin bincode enums read an ordinal u32.
                    serializer.serialize_u32(*self as u32)
                }
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                if !deserializer.is_human_readable() {
                    let index = u32::deserialize(deserializer)?;
                    return Self::ALL.get(index as usize).copied().ok_or_else(|| {
                        serde::de::Error::custom(format_args!("unknown {} variant index {index}", stringify!($name)))
                    });
                }
                struct Visitor;

                impl serde::de::Visitor<'_> for Visitor {
                    type Value = $name;

                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("a string")
                    }

                    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<$name, E> {
                        Ok($name::from(value))
                    }
                }

                deserializer.deserialize_str(Visitor)
            }
        }
    };
}

client_enum! {
    /// The kind of shell this core runs in. It changes the caches and how much
    /// history a thread loads, never what the server is told it can do.
    ClientSurface {
        Desktop = "desktop",
        Mobile = "mobile",
    } default Desktop
}

client_enum! {
    /// Which screen the shell shows. `Empty` is the launch screen with nothing
    /// selected yet; the shells still see `empty` in the view.
    ScreenRoute {
        Empty = "",
        Thread = "thread",
        NewThread = "new-thread",
        Issues = "issues",
        PullRequests = "pull-requests",
        Limits = "limits",
        Usage = "usage",
        Settings = "settings",
        HostTerminals = "host-terminals",
        Bots = "bots",
    } default Empty
}

client_enum! {
    /// A tab of the right panel. `Empty` is the state before a tab is picked
    /// (the shell shows the changes). `Diff` stays in the wire type for older
    /// shells; the core normalises it to `Files` in the Changes mode.
    PanelTab {
        Empty = "",
        Diff = "diff",
        Terminal = "terminal",
        Files = "files",
        Git = "git",
        Artifacts = "artifacts",
        SideChat = "side-chat",
        Agents = "agents",
        PullRequest = "pr",
        Bot = "bot",
    } default Empty
}

client_enum! {
    /// Whether the session has an artifact gallery worth offering. `Unknown`
    /// is shown like `Present`: an older server may not know how to say.
    ArtifactPresence {
        Unknown = "unknown",
        Absent = "absent",
        Present = "present",
    } default Unknown
}

client_enum! {
    /// What the Files panel shows: the workspace's changes, or all its files.
    FilesMode {
        Changes = "changes",
        AllFiles = "all",
    } default Changes
}

client_enum! {
    /// Whether a session-scoped panel tab applies to the selected session.
    /// `Unknown` is shown like `Present`: the session's git state is still
    /// loading, and an older server may not report it.
    TabAvailability {
        Unknown = "unknown",
        Absent = "absent",
        Present = "present",
    } default Unknown
}

client_enum! {
    /// The kind of a transcript row (`ItemView.kind`). The shells see the
    /// spelling through the view as they always have.
    TranscriptRowKind {
        Empty = "",
        User = "user",
        Assistant = "assistant",
        Reasoning = "reasoning",
        Command = "command",
        FileChange = "file_change",
        Tool = "tool",
        Approval = "approval",
        Question = "question",
        Plan = "plan",
        Error = "error",
        Notice = "notice",
        Todo = "todo",
        Artifact = "artifact",
        Subagent = "subagent",
    } default Empty
}

client_enum! {
    /// What a patch or an old/new edit did to a file (`DiffFileView.change`).
    DiffChangeKind {
        Modified = "modified",
        Added = "added",
        Deleted = "deleted",
        Renamed = "renamed",
        Binary = "binary",
    } default Modified
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_spellings_are_the_ones_the_shells_know() {
        assert_eq!(ClientSurface::Mobile.as_str(), "mobile");
        assert_eq!(ScreenRoute::NewThread.as_str(), "new-thread");
        assert_eq!(ScreenRoute::from("settings").as_str(), "settings");
        assert_eq!(PanelTab::SideChat.as_str(), "side-chat");
        assert_eq!(TranscriptRowKind::FileChange.as_str(), "file_change");
        assert_eq!(DiffChangeKind::Binary.as_str(), "binary");
        assert_eq!(ScreenRoute::from(""), ScreenRoute::Empty);
        assert_eq!(PanelTab::from("artifacts"), PanelTab::Artifacts);
        assert_eq!(DiffChangeKind::from("renamed"), DiffChangeKind::Renamed);
        assert_eq!(
            TranscriptRowKind::from("a newer row"),
            TranscriptRowKind::Empty,
            "a closed set reads an unknown value as its default"
        );
    }

    #[test]
    fn enums_serialize_as_their_wire_strings() {
        assert_eq!(
            serde_json::to_value(DiffChangeKind::Added).unwrap(),
            serde_json::json!("added")
        );
        assert_eq!(
            serde_json::from_str::<PanelTab>("\"git\"").unwrap(),
            PanelTab::Git
        );
        assert_eq!(
            serde_json::to_value(TranscriptRowKind::FileChange).unwrap(),
            serde_json::json!("file_change")
        );
    }
    #[test]
    fn native_bridge_enums_use_the_generated_bincode_indices() {
        use crux_core::bridge::{BincodeFfiFormat, FfiFormat};

        fn check<T>(variants: &[T])
        where
            T: Serialize + serde::de::DeserializeOwned + std::fmt::Debug + PartialEq,
        {
            for (index, variant) in variants.iter().enumerate() {
                let mut bytes = Vec::new();
                BincodeFfiFormat::serialize(&mut bytes, variant).expect("enum serializes");
                assert_eq!(bytes, (index as u32).to_le_bytes());
                let decoded: T = BincodeFfiFormat::deserialize(&bytes).expect("enum deserializes");
                assert_eq!(&decoded, variant);
            }
        }

        check(PanelTab::ALL);
        check(DiffChangeKind::ALL);
        check(TranscriptRowKind::ALL);
        assert!(BincodeFfiFormat::deserialize::<PanelTab>(&u32::MAX.to_le_bytes()).is_err());
    }
}
