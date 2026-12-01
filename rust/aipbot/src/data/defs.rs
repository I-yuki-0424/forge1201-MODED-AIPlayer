//! The plain definitions the Registry holds. Field names follow minecraft-data (and so prismarine-registry) in snake case; names are bare for the
//! `minecraft` namespace ("stone") and namespaced otherwise ("create:brass_casing").

/// A collision box: x0, y0, z0, x1, y1, z1 inside the cell, as minecraft-data gives it.
pub type Box6 = [f64; 6];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundingBox {
    Block,
    Empty,
}

impl BoundingBox {
    /// The string prismarine-block's `boundingBox` holds.
    pub fn as_str(self) -> &'static str {
        match self {
            BoundingBox::Block => "block",
            BoundingBox::Empty => "empty",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    /// `true` is value index 0, `false` index 1 (prismarine's `propValue`: `!value`).
    Bool,
    /// Named values.
    Enum,
    /// Numeric values, listed as strings ("0", "1", ...): prismarine returns the string.
    Int,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub name: String,
    pub kind: PropKind,
    /// The values in index order; empty for `Bool`.
    pub values: Vec<String>,
}

impl Property {
    pub fn num_values(&self) -> u32 {
        match self.kind {
            PropKind::Bool => 2,
            _ => self.values.len() as u32,
        }
    }

    /// The value at `idx` (prismarine-block's `propValue`).
    pub fn value(&self, idx: u32) -> Option<PropValue<'_>> {
        match self.kind {
            PropKind::Bool => match idx {
                0 => Some(PropValue::Bool(true)),
                1 => Some(PropValue::Bool(false)),
                _ => None,
            },
            _ => self.values.get(idx as usize).map(|s| PropValue::Str(s)),
        }
    }

    /// The index of a value given as text ("true"/"false" for a bool).
    pub fn index_of(&self, text: &str) -> Option<u32> {
        match self.kind {
            PropKind::Bool => match text {
                "true" => Some(0),
                "false" => Some(1),
                _ => None,
            },
            _ => self.values.iter().position(|v| v == text).map(|i| i as u32),
        }
    }
}

/// One property value of a state, borrowed from the registry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PropValue<'a> {
    Bool(bool),
    Str(&'a str),
}

impl PropValue<'_> {
    /// "true", "false" or the string.
    pub fn text(&self) -> &str {
        match self {
            PropValue::Bool(true) => "true",
            PropValue::Bool(false) => "false",
            PropValue::Str(s) => s,
        }
    }
    /// JS `Number(value)` for the numeric strings and booleans of a state's properties (NaN for anything else).
    pub fn number(&self) -> f64 {
        match self {
            PropValue::Bool(b) => f64::from(u8::from(*b)),
            PropValue::Str(s) => js_number(s),
        }
    }
}

/// JS `Number(string)` for the strings block properties hold: empty is 0, decimal numbers parse, anything else NaN.
pub fn js_number(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    if t.bytes().all(|c| {
        c.is_ascii_digit() || c == b'.' || c == b'-' || c == b'+' || c == b'e' || c == b'E'
    }) {
        return t.parse::<f64>().unwrap_or(f64::NAN);
    }
    f64::NAN
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockDef {
    pub id: u32,
    pub name: String,
    pub display_name: String,
    pub hardness: f64,
    pub resistance: f64,
    pub stack_size: u32,
    pub diggable: bool,
    /// minecraft-data's material string ("mineable/pickaxe", "default", ...): the key of `Registry::material`.
    pub material: String,
    pub transparent: bool,
    pub emit_light: u8,
    pub filter_light: u8,
    pub min_state: u32,
    pub max_state: u32,
    pub default_state: u32,
    pub bounding_box: BoundingBox,
    /// In declaration order: the first property varies slowest (state = min_state + sum of index x stride).
    pub props: Vec<Property>,
    /// Item ids that harvest the block, ascending; `None`: any hand does.
    pub harvest_tools: Option<Vec<u32>>,
    pub drops: Vec<u32>,
}

impl BlockDef {
    pub fn state_count(&self) -> u32 {
        self.max_state - self.min_state + 1
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemDef {
    pub id: u32,
    pub name: String,
    pub display_name: String,
    pub stack_size: u32,
    pub max_durability: Option<u32>,
    pub enchant_categories: Option<Vec<String>>,
    /// Names of the items that repair it.
    pub repair_with: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EntityDef {
    pub id: u32,
    pub internal_id: u32,
    pub name: String,
    pub display_name: String,
    pub width: f64,
    pub height: f64,
    /// minecraft-data's `type` ("mob", "animal", "player", ...).
    pub kind: String,
    pub category: String,
    pub metadata_keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnchantDef {
    pub id: u32,
    pub name: String,
    pub display_name: String,
    pub max_level: u32,
    pub min_cost: (f64, f64),
    pub max_cost: (f64, f64),
    pub treasure_only: bool,
    pub curse: bool,
    pub exclude: Vec<String>,
    pub category: String,
    pub weight: u32,
    pub tradeable: bool,
    pub discoverable: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FoodDef {
    /// The item id.
    pub id: u32,
    pub name: String,
    pub stack_size: u32,
    pub display_name: String,
    pub food_points: f64,
    pub saturation: f64,
    pub effective_quality: f64,
    pub saturation_ratio: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectDef {
    pub id: u32,
    /// minecraft-data's capitalised name ("Haste", "MiningFatigue").
    pub name: String,
    pub display_name: String,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BiomeDef {
    pub id: u32,
    pub name: String,
    pub category: String,
    pub temperature: f64,
    pub has_precipitation: bool,
    pub dimension: String,
    pub display_name: String,
    pub color: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttributeDef {
    /// minecraft-data's camel-case name ("movementSpeed").
    pub name: String,
    /// The resource name the server sends ("minecraft:generic.movement_speed").
    pub resource: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RecipeShape {
    /// Row-major `rows x cols` item ids, -1 for an empty cell.
    Shaped {
        rows: u32,
        cols: u32,
        cells: Vec<i32>,
    },
    Shapeless(Vec<i32>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub result_id: u32,
    pub result_count: u32,
    pub shape: RecipeShape,
}
