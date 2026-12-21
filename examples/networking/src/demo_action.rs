/// A small, game-specific action used to demonstrate `netclient`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum DemoAction {
    /// Create a unit of the given type at a map location.
    CreateUnit { unit_type: u32, at: u64 },
    /// Move an existing unit to a map location.
    MoveUnit { unit: u64, to: u64 },
    /// Construct a structure at a map location.
    Construct { structure: u32, at: u64 },
}

impl DemoAction {
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::CreateUnit { unit_type, at } => {
                format!("Create unit type {unit_type} at location {at}")
            }
            Self::MoveUnit { unit, to } => format!("Move unit {unit} to location {to}"),
            Self::Construct { structure, at } => {
                format!("Construct structure {structure} at location {at}")
            }
        }
    }
}
