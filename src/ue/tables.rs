//! The stock DataTables that make up ACR's stage menu.

use super::uprops::{self, Field};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TableKind {
    Levels,
    Tracks,
    TracksVariants,
    TracksLocations,
    TracksTextures,
    TracksLocationsLogos,
    TracksLocationsBackgrounds,
    RallyWeekendCalendarPreset,
    LoadingScreen,
}

impl TableKind {
    pub const ALL: [TableKind; 9] = [
        TableKind::Levels,
        TableKind::Tracks,
        TableKind::TracksVariants,
        TableKind::TracksLocations,
        TableKind::TracksTextures,
        TableKind::TracksLocationsLogos,
        TableKind::TracksLocationsBackgrounds,
        TableKind::RallyWeekendCalendarPreset,
        TableKind::LoadingScreen,
    ];

    /// File path inside the containers.
    pub fn rel_path(self) -> &'static str {
        match self {
            TableKind::Levels => "acr/Content/Data/Database/Main/Common/DT_Levels.uasset",
            TableKind::Tracks => "acr/Content/Data/Database/Main/TrackSelection/DT_Tracks.uasset",
            TableKind::TracksVariants => "acr/Content/Data/Database/Main/TrackSelection/DT_TracksVariants.uasset",
            TableKind::TracksLocations => "acr/Content/Data/Database/Main/TrackSelection/DT_TracksLocations.uasset",
            TableKind::TracksTextures => "acr/Content/Data/Database/Main/TrackSelection/DT_TracksTextures.uasset",
            TableKind::TracksLocationsLogos => {
                "acr/Content/Data/Database/Main/TrackSelection/DT_TracksLocationsLogos.uasset"
            }
            TableKind::TracksLocationsBackgrounds => {
                "acr/Content/Data/Database/Main/TrackSelection/DT_TracksLocationsBackgrounds.uasset"
            }
            TableKind::RallyWeekendCalendarPreset => {
                "acr/Content/Data/Database/Main/Common/DT_RallyWeekendCalendarPreset.uasset"
            }
            TableKind::LoadingScreen => "acr/Content/Data/UI/Datatable/DT_LoadingScreen.uasset",
        }
    }

    pub fn file_name(self) -> &'static str {
        self.rel_path().rsplit('/').next().unwrap().trim_end_matches(".uasset")
    }

    pub fn package_name(self) -> String {
        super::iostore::package_name_from_path(self.rel_path()).unwrap()
    }

    pub fn schema(self) -> &'static [Field] {
        match self {
            TableKind::Levels
            | TableKind::TracksTextures
            | TableKind::TracksLocationsLogos
            | TableKind::TracksLocationsBackgrounds => uprops::SOFT_ASSET_ROW,
            TableKind::Tracks => uprops::TRACK_ROW,
            TableKind::TracksVariants => uprops::VARIANT_ROW,
            TableKind::TracksLocations => uprops::LOCATION_ROW,
            TableKind::RallyWeekendCalendarPreset => uprops::CALENDAR_PRESET_ROW,
            TableKind::LoadingScreen => uprops::LOADING_SCREEN_ROW,
        }
    }

    pub fn from_rel_path(path: &str) -> Option<TableKind> {
        Self::ALL.into_iter().find(|k| k.rel_path().eq_ignore_ascii_case(path))
    }
}
