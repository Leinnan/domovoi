/// The failure of a call that cannot fail, and the element of a list that is
/// always empty: a type with no value.
#[derive(Debug, Clone, Copy)]
pub enum Never {}

impl serde::Serialize for Never {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        match *self {}
    }
}
