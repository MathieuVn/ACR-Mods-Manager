//! Unversioned property serialization (cooked UE5 data) for the structs used by ACR's menu DataTables.
//!
//! Cooked packages store properties without names or types, so each row struct needs its layout ahead of time.
//! The layouts below describe ACR 0.7 (UE 5.6). Decoding fails if the data does not match them exactly.

use anyhow::{Context, Result, bail, ensure};

use super::bin::{Reader, UString, WriteExt};
use super::zen::ZenPackage;

#[derive(Debug, PartialEq)]
pub enum Ty {
    Bool,
    U8,
    I32,
    I64,
    F32,
    Vector2D,
    Name,
    Text,
    SoftObjectPath,
    Struct(&'static [Field]),
    Array(&'static Ty),
    Set(&'static Ty),
    Map(&'static Ty, &'static Ty),
    Optional(&'static Ty),
    /// A property whose layout is unknown; decoding fails if it is ever serialized with a value.
    Unknown,
}

#[derive(Debug, PartialEq)]
pub struct Field {
    pub name: &'static str,
    pub ty: Ty,
}

const fn f(name: &'static str, ty: Ty) -> Field {
    Field { name, ty }
}

pub static DB_REF: &[Field] = &[f("Table", Ty::Name), f("Row", Ty::Name)];
static TY_DB_REF: Ty = Ty::Struct(DB_REF);
static TY_F32: Ty = Ty::F32;

/// Row struct of the tables that only point at an asset (levels, textures, logos, backgrounds).
pub static SOFT_ASSET_ROW: &[Field] = &[f("Asset", Ty::SoftObjectPath)];

pub static LOADING_SCREEN_ROW: &[Field] = &[f("MapName", Ty::Name), f("LoadingScreenTexture", Ty::SoftObjectPath)];

static WEATHER_PRESET_OPTION: &[Field] =
    &[f("WeatherType", Ty::U8), f("RandomUniform", Ty::F32), f("bRandom", Ty::Bool)];
static WEATHER_TIME: &[Field] = &[f("TimeSeconds", Ty::F32)];
static WEATHER_OPTIONS: &[Field] = &[
    f("Preset", Ty::Struct(WEATHER_PRESET_OPTION)),
    f("TargetPreset", Ty::Struct(WEATHER_PRESET_OPTION)),
    f("TargetWeatherProbability", Ty::U8),
    f("WeatherPersistency", Ty::U8),
    f("bDynamicWeather", Ty::Bool),
    f("StartingTime", Ty::Struct(WEATHER_TIME)),
    f("TimeSpeed", Ty::U8),
    f("Seed", Ty::I32),
    f("StartingWetness", Ty::F32),
    f("StartingAccumulatedSnow", Ty::F32),
    f("StartingGripLevel", Ty::U8),
];
static WEEKEND_DAY_ENTRY: &[Field] = &[
    f("PreRaceZone", Ty::Struct(DB_REF)),
    f("Track", Ty::Struct(DB_REF)),
    f("WeatherOptions", Ty::Struct(WEATHER_OPTIONS)),
];
static TY_WEEKEND_DAY_ENTRY: Ty = Ty::Struct(WEEKEND_DAY_ENTRY);
static WEEKEND_DAY: &[Field] = &[f("WeekDay", Ty::Struct(DB_REF)), f("Entries", Ty::Array(&TY_WEEKEND_DAY_ENTRY))];
static TY_WEEKEND_DAY: Ty = Ty::Struct(WEEKEND_DAY);

pub static CALENDAR_PRESET_ROW: &[Field] = &[
    f("Name", Ty::Text),
    f("Location", Ty::Struct(DB_REF)),
    f("CalendarDays", Ty::Array(&TY_WEEKEND_DAY)),
    f("PresetDescription", Ty::Text),
    f("bChallengeCalendar", Ty::Bool),
];

static TY_UNKNOWN: Ty = Ty::Unknown;

pub static TRACK_ROW: &[Field] = &[
    f("Name", Ty::Text),
    f("Map", Ty::Struct(DB_REF)),
    f("TrackImage", Ty::Struct(DB_REF)),
    f("LobbyTrackImage", Ty::Struct(DB_REF)),
    f("Asset", Ty::Struct(DB_REF)),
    f("Location", Ty::Struct(DB_REF)),
    f("Variants", Ty::Set(&TY_DB_REF)),
    f("RaceEventTypes", Ty::Set(&TY_DB_REF)),
    f("WeatherTypesDistribution", Ty::Struct(DB_REF)),
    f("OptimalAirTemperature", Ty::F32),
    f("FixedWeatherOptions", Ty::Optional(&TY_UNKNOWN)),
];

static DIFFICULTY_LEVEL_DATA: &[Field] = &[f("Value", Ty::I32), f("Range", Ty::Struct(DB_REF))];
static SURFACE_TYPE_DATA: &[Field] = &[f("SurfaceType", Ty::Struct(DB_REF)), f("Percentage", Ty::F32)];
static TY_SURFACE_TYPE_DATA: Ty = Ty::Struct(SURFACE_TYPE_DATA);

pub static LOCATION_ROW: &[Field] = &[
    f("Name", Ty::Text),
    f("HistoryAndTrivia", Ty::Text),
    f("Logo", Ty::Struct(DB_REF)),
    f("BackgroundImage", Ty::Struct(DB_REF)),
    f("Country", Ty::Struct(DB_REF)),
    f("Discipline", Ty::Struct(DB_REF)),
    f("Tracks", Ty::Set(&TY_DB_REF)),
    f("DefaultVariant", Ty::Struct(DB_REF)),
    f("DifficultyLevelData", Ty::Struct(DIFFICULTY_LEVEL_DATA)),
    f("SurfaceTypesData", Ty::Array(&TY_SURFACE_TYPE_DATA)),
];

static GEO_COORDS: &[Field] = &[f("Latitude", Ty::I64), f("Longitude", Ty::I64)];
static DATA_LAYER_SET: &[Field] = &[f("Value", Ty::Set(&TY_DB_REF))];
static TY_DATA_LAYER_SET: Ty = Ty::Struct(DATA_LAYER_SET);
static VARIANT_DATA_LAYERS: &[Field] =
    &[f("Common", Ty::Struct(DATA_LAYER_SET)), f("RaceEventTypes", Ty::Map(&TY_DB_REF, &TY_DATA_LAYER_SET))];
static SECTOR_DATA: &[Field] =
    &[f("Length", Ty::F32), f("SurfaceType", Ty::Struct(DB_REF)), f("DegradationLevel", Ty::Struct(DB_REF))];
static TY_SECTOR_DATA: Ty = Ty::Struct(SECTOR_DATA);

pub static VARIANT_ROW: &[Field] = &[
    f("Name", Ty::Text),
    f("StageName", Ty::Text),
    f("Track", Ty::Struct(DB_REF)),
    f("SurfaceTypes", Ty::Map(&TY_DB_REF, &TY_F32)),
    f("CarSetupDefaultSurfaceType", Ty::Struct(DB_REF)),
    f("TireCompounds", Ty::Struct(DB_REF)),
    f("Length", Ty::F32),
    f("Elevation", Ty::Vector2D),
    f("ElevationAtStart", Ty::Optional(&TY_F32)),
    f("AverageRoadWidness", Ty::F32),
    f("StartLocation", Ty::Struct(GEO_COORDS)),
    f("VariantImage", Ty::Struct(DB_REF)),
    f("LobbyVariantImage", Ty::Struct(DB_REF)),
    f("MapSmall", Ty::Struct(DB_REF)),
    f("ElevationMap", Ty::Struct(DB_REF)),
    f("DifficultyLevel", Ty::I32),
    f("DegradationLevel", Ty::Struct(DB_REF)),
    f("DataLayers", Ty::Struct(VARIANT_DATA_LAYERS)),
    f("Sectors", Ty::Array(&TY_SECTOR_DATA)),
    f("CarsData", Ty::Struct(DB_REF)),
    f("WeatherConfig", Ty::Struct(DB_REF)),
    f("bIsCircuit", Ty::Bool),
];

/// An FName, resolved to its text so values can move between packages with different name maps.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name {
    pub text: String,
    /// Stored FName number: 0 for none, otherwise suffix + 1.
    pub number: u32,
}

impl Name {
    pub fn new(text: &str) -> Self {
        Self { text: text.to_string(), number: 0 }
    }

    pub fn display(&self) -> String {
        if self.number == 0 { self.text.clone() } else { format!("{}_{}", self.text, self.number - 1) }
    }

    pub fn matches(&self, other: &Name) -> bool {
        self.number == other.number && self.text.eq_ignore_ascii_case(&other.text)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Text {
    None { flags: u32, invariant: Option<Option<UString>> },
    Base { flags: u32, namespace: Option<UString>, key: Option<UString>, source: Option<UString> },
    StringTable { flags: u32, table: Name, key: Option<UString> },
}

impl Text {
    /// Displayable string: the literal text, or the string table key for localized text.
    pub fn display(&self) -> Option<String> {
        match self {
            Text::None { invariant, .. } => invariant.clone().flatten().map(|s| s.text),
            Text::Base { source, .. } => source.as_ref().map(|s| s.text.clone()),
            Text::StringTable { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Serialized as zero through the zero mask.
    Zero,
    Bool(bool),
    U8(u8),
    I32(i32),
    I64(i64),
    F32(f32),
    Vector2D(f64, f64),
    Name(Name),
    Text(Text),
    SoftObjectPath { package: Name, asset: Name, sub_path: Option<UString> },
    Struct(Struct),
    Array(Vec<Value>),
    Set(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Optional(Option<Box<Value>>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Struct {
    pub schema: &'static [Field],
    /// Serialized properties as (schema index, value), in schema order.
    pub fields: Vec<(usize, Value)>,
}

impl Struct {
    fn index(&self, name: &str) -> usize {
        self.schema.iter().position(|f| f.name == name).unwrap_or_else(|| panic!("no field {name} in schema"))
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        let i = self.index(name);
        self.fields.iter().find(|(j, _)| *j == i).map(|(_, v)| v)
    }

    pub fn set(&mut self, name: &str, value: Value) {
        let i = self.index(name);
        match self.fields.iter_mut().find(|(j, _)| *j == i) {
            Some(slot) => slot.1 = value,
            None => {
                self.fields.push((i, value));
                self.fields.sort_by_key(|(j, _)| *j);
            }
        }
    }

    pub fn text(&self, name: &str) -> Option<&Text> {
        match self.get(name)? {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn f32(&self, name: &str) -> Option<f32> {
        match self.get(name)? {
            Value::F32(v) => Some(*v),
            Value::Zero => Some(0.0),
            _ => None,
        }
    }

    /// Row name of a `{Table, Row}` database reference field.
    pub fn db_ref(&self, name: &str) -> Option<&Name> {
        match self.get(name)? {
            Value::Struct(s) => s.ref_row(),
            _ => None,
        }
    }

    /// For a `{Table, Row}` struct: the row name.
    pub fn ref_row(&self) -> Option<&Name> {
        match self.get("Row")? {
            Value::Name(n) => Some(n),
            _ => None,
        }
    }

    pub fn soft_package(&self, name: &str) -> Option<&Name> {
        match self.get(name)? {
            Value::SoftObjectPath { package, .. } => Some(package),
            _ => None,
        }
    }

    /// The `{Table, Row}` references held in a set field.
    pub fn ref_set(&self, name: &str) -> Vec<Name> {
        match self.get(name) {
            Some(Value::Set(items)) => items
                .iter()
                .filter_map(|v| match v {
                    Value::Struct(s) => s.ref_row().cloned(),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

pub fn db_ref_value(table: &str, row: &Name) -> Value {
    Value::Struct(Struct {
        schema: DB_REF,
        fields: vec![(0, Value::Name(Name::new(table))), (1, Value::Name(row.clone()))],
    })
}

struct Decoder<'a, 'p> {
    r: Reader<'a>,
    pkg: &'p ZenPackage,
}

impl Decoder<'_, '_> {
    fn name(&mut self) -> Result<Name> {
        let index = self.r.u32()?;
        let number = self.r.u32()?;
        ensure!(index & 0xC000_0000 == 0, "unexpected non-package FName");
        Ok(Name { text: self.pkg.name(index)?.to_string(), number })
    }

    fn structure(&mut self, schema: &'static [Field]) -> Result<Struct> {
        let mut frags = Vec::new();
        loop {
            let packed = self.r.u16()?;
            let skip = (packed & 0x7f) as usize;
            let has_zeroes = packed & 0x80 != 0;
            let is_last = packed & 0x100 != 0;
            let values = (packed >> 9) as usize;
            frags.push((skip, values, has_zeroes));
            if is_last {
                break;
            }
        }
        let zero_bits: usize = frags.iter().filter(|f| f.2).map(|f| f.1).sum();
        let mask = if zero_bits == 0 {
            &[][..]
        } else if zero_bits <= 8 {
            self.r.take(1)?
        } else if zero_bits <= 16 {
            self.r.take(2)?
        } else {
            self.r.take(zero_bits.div_ceil(32) * 4)?
        };
        let mut fields = Vec::new();
        let mut index = 0;
        let mut bit = 0;
        for (skip, values, has_zeroes) in frags {
            index += skip;
            for _ in 0..values {
                let field = schema.get(index).with_context(|| format!("property index {index} beyond the known layout"))?;
                let zero = has_zeroes && {
                    let z = mask[bit / 8] >> (bit % 8) & 1 != 0;
                    bit += 1;
                    z
                };
                let value = if zero {
                    Value::Zero
                } else {
                    self.value(&field.ty).with_context(|| format!("in property {}", field.name))?
                };
                fields.push((index, value));
                index += 1;
            }
        }
        Ok(Struct { schema, fields })
    }

    fn value(&mut self, ty: &'static Ty) -> Result<Value> {
        Ok(match ty {
            Ty::Bool => Value::Bool(self.r.u8()? != 0),
            Ty::U8 => Value::U8(self.r.u8()?),
            Ty::I32 => Value::I32(self.r.i32()?),
            Ty::I64 => Value::I64(self.r.i64()?),
            Ty::F32 => Value::F32(self.r.f32()?),
            Ty::Vector2D => Value::Vector2D(self.r.f64()?, self.r.f64()?),
            Ty::Name => Value::Name(self.name()?),
            Ty::Text => Value::Text(self.text()?),
            Ty::SoftObjectPath => {
                Value::SoftObjectPath { package: self.name()?, asset: self.name()?, sub_path: self.r.fstring()? }
            }
            Ty::Struct(schema) => Value::Struct(self.structure(schema)?),
            Ty::Array(inner) => {
                let n = self.r.count(1)?;
                Value::Array((0..n).map(|_| self.value(inner)).collect::<Result<_>>()?)
            }
            Ty::Set(inner) => {
                ensure!(self.r.i32()? == 0, "set with removed elements");
                let n = self.r.count(1)?;
                Value::Set((0..n).map(|_| self.value(inner)).collect::<Result<_>>()?)
            }
            Ty::Map(k, v) => {
                ensure!(self.r.i32()? == 0, "map with removed elements");
                let n = self.r.count(1)?;
                Value::Map((0..n).map(|_| Ok((self.value(k)?, self.value(v)?))).collect::<Result<_>>()?)
            }
            Ty::Optional(inner) => match self.r.u32()? {
                0 => Value::Optional(None),
                _ => Value::Optional(Some(Box::new(self.value(inner)?))),
            },
            Ty::Unknown => bail!("property with an unknown layout is set"),
        })
    }

    fn text(&mut self) -> Result<Text> {
        let flags = self.r.u32()?;
        let history = self.r.u8()? as i8;
        Ok(match history {
            -1 => {
                let invariant = if self.r.u32()? != 0 { Some(self.r.fstring()?) } else { None };
                Text::None { flags, invariant }
            }
            0 => Text::Base { flags, namespace: self.r.fstring()?, key: self.r.fstring()?, source: self.r.fstring()? },
            11 => Text::StringTable { flags, table: self.name()?, key: self.r.fstring()? },
            h => bail!("unsupported text history type {h}"),
        })
    }
}

struct Encoder<'p> {
    out: Vec<u8>,
    pkg: &'p mut ZenPackage,
}

impl Encoder<'_> {
    fn name(&mut self, n: &Name) {
        let index = self.pkg.intern(&n.text);
        self.out.u32(index);
        self.out.u32(n.number);
    }

    /// Mirrors UE's `FUnversionedHeaderBuilder`.
    fn structure(&mut self, s: &Struct) {
        const MAX: usize = 127;
        #[derive(Default)]
        struct Frag {
            skip: usize,
            values: usize,
            has_zeroes: bool,
        }
        let mut frags = vec![Frag::default()];
        let mut zero_mask: Vec<bool> = Vec::new();
        let trim = |frag: &Frag, mask: &mut Vec<bool>| {
            if !frag.has_zeroes {
                mask.truncate(mask.len() - frag.values);
            }
        };
        let mut present = s.fields.iter().peekable();
        for index in 0..s.schema.len() {
            match present.next_if(|(i, _)| *i == index) {
                Some((_, value)) => {
                    if frags.last().unwrap().values == MAX {
                        trim(frags.last().unwrap(), &mut zero_mask);
                        frags.push(Frag::default());
                    }
                    let last = frags.last_mut().unwrap();
                    last.values += 1;
                    let zero = matches!(value, Value::Zero);
                    last.has_zeroes |= zero;
                    zero_mask.push(zero);
                }
                None => {
                    let last = frags.last().unwrap();
                    if last.values > 0 || last.skip == MAX {
                        trim(last, &mut zero_mask);
                        frags.push(Frag::default());
                    }
                    frags.last_mut().unwrap().skip += 1;
                }
            }
        }
        trim(frags.last().unwrap(), &mut zero_mask);
        if frags.len() > 1 && frags.last().unwrap().values == 0 {
            frags.pop();
        }
        let n = frags.len();
        for (i, fr) in frags.iter().enumerate() {
            let packed = fr.skip as u16
                | if fr.has_zeroes { 0x80 } else { 0 }
                | if i + 1 == n { 0x100 } else { 0 }
                | (fr.values as u16) << 9;
            self.out.u16(packed);
        }
        if !zero_mask.is_empty() {
            let words = if zero_mask.len() <= 8 {
                1
            } else if zero_mask.len() <= 16 {
                2
            } else {
                zero_mask.len().div_ceil(32) * 4
            };
            let mut bytes = vec![0u8; words];
            for (i, &z) in zero_mask.iter().enumerate() {
                if z {
                    bytes[i / 8] |= 1 << (i % 8);
                }
            }
            self.out.extend_from_slice(&bytes);
        }
        for (_, v) in &s.fields {
            self.value(v);
        }
    }

    fn value(&mut self, v: &Value) {
        match v {
            Value::Zero => {}
            Value::Bool(b) => self.out.u8(*b as u8),
            Value::U8(b) => self.out.u8(*b),
            Value::I32(x) => self.out.i32(*x),
            Value::I64(x) => self.out.i64(*x),
            Value::F32(x) => self.out.f32(*x),
            Value::Vector2D(x, y) => {
                self.out.f64(*x);
                self.out.f64(*y);
            }
            Value::Name(n) => self.name(n),
            Value::Text(t) => self.text(t),
            Value::SoftObjectPath { package, asset, sub_path } => {
                self.name(package);
                self.name(asset);
                self.out.fstring(sub_path.as_ref());
            }
            Value::Struct(s) => self.structure(s),
            Value::Array(items) => {
                self.out.i32(items.len() as i32);
                items.iter().for_each(|i| self.value(i));
            }
            Value::Set(items) => {
                self.out.i32(0);
                self.out.i32(items.len() as i32);
                items.iter().for_each(|i| self.value(i));
            }
            Value::Map(entries) => {
                self.out.i32(0);
                self.out.i32(entries.len() as i32);
                for (k, v) in entries {
                    self.value(k);
                    self.value(v);
                }
            }
            Value::Optional(o) => match o {
                None => self.out.u32(0),
                Some(v) => {
                    self.out.u32(1);
                    self.value(v);
                }
            },
        }
    }

    fn text(&mut self, t: &Text) {
        match t {
            Text::None { flags, invariant } => {
                self.out.u32(*flags);
                self.out.u8(-1i8 as u8);
                match invariant {
                    None => self.out.u32(0),
                    Some(s) => {
                        self.out.u32(1);
                        self.out.fstring(s.as_ref());
                    }
                }
            }
            Text::Base { flags, namespace, key, source } => {
                self.out.u32(*flags);
                self.out.u8(0);
                self.out.fstring(namespace.as_ref());
                self.out.fstring(key.as_ref());
                self.out.fstring(source.as_ref());
            }
            Text::StringTable { flags, table, key } => {
                self.out.u32(*flags);
                self.out.u8(11);
                self.name(table);
                self.out.fstring(key.as_ref());
            }
        }
    }
}

/// A decoded `UDataTable` export.
#[derive(Clone, Debug)]
pub struct DataTable {
    /// The table object's own properties (row struct reference), kept as is.
    prefix: Vec<u8>,
    pub rows: Vec<(Name, Struct)>,
}

const TABLE_PREFIX_LEN: usize = 10;

impl DataTable {
    pub fn decode(pkg: &ZenPackage, schema: &'static [Field]) -> Result<Self> {
        let data = &pkg.export_data;
        ensure!(data.len() >= TABLE_PREFIX_LEN + 4, "DataTable export too small");
        let mut d = Decoder { r: Reader::at(data, TABLE_PREFIX_LEN), pkg };
        let n = d.r.count(9)?;
        let mut rows = Vec::with_capacity(n);
        for i in 0..n {
            let name = d.name()?;
            let row = d.structure(schema).with_context(|| format!("row {i} ({})", name.display()))?;
            rows.push((name, row));
        }
        ensure!(d.r.remaining() == 0, "{} unread bytes after the rows: the table layout changed", d.r.remaining());
        Ok(Self { prefix: data[..TABLE_PREFIX_LEN].to_vec(), rows })
    }

    /// Serializes into `pkg`'s export, adding the names it needs to `pkg`'s name map.
    pub fn encode_into(&self, pkg: &mut ZenPackage) {
        let mut e = Encoder { out: self.prefix.clone(), pkg };
        e.out.i32(self.rows.len() as i32);
        for (name, row) in &self.rows {
            e.name(name);
            e.structure(row);
        }
        let out = e.out;
        pkg.export_data = out;
    }

    pub fn row(&self, name: &Name) -> Option<&Struct> {
        self.rows.iter().find(|(n, _)| n.matches(name)).map(|(_, r)| r)
    }

    pub fn has_row(&self, name: &Name) -> bool {
        self.row(name).is_some()
    }
}
