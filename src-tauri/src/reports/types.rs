use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum ReportSection {
    CaseInformation,
    /// Retired: kept so older saved report manifests still load.
    EvidenceSources,
    Artifacts,
    Media,
    /// Retired: kept so older saved report manifests still load.
    Timeline,
    /// Retired: kept so older saved report manifests still load.
    ProcessingLog,
}

impl ReportSection {
    /// Whether new reports can include this section.
    pub fn generated(self) -> bool {
        matches!(self, Self::CaseInformation | Self::Artifacts | Self::Media)
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::CaseInformation => "caseInformation",
            Self::EvidenceSources => "evidenceSources",
            Self::Artifacts => "artifacts",
            Self::Media => "media",
            Self::Timeline => "timeline",
            Self::ProcessingLog => "processingLog",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::CaseInformation => "Case information",
            Self::EvidenceSources => "Evidence sources",
            Self::Artifacts => "Tagged artifact records",
            Self::Media => "Classified media",
            Self::Timeline => "Timeline events",
            Self::ProcessingLog => "Processing history and logs",
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportRequest {
    pub title: String,
    pub examiner: String,
    pub notes: String,
    pub sections: Vec<ReportSection>,
    /// Filled in at generation with every datasource in the case; not chosen by the examiner.
    #[serde(default)]
    pub datasource_ids: Vec<String>,
    /// Media classification values (Project VIC 0–4, custom 5+) whose media is exported.
    #[serde(default)]
    pub media_categories: Vec<i64>,
    /// Artifact row tag names whose tagged rows are exported.
    #[serde(default)]
    pub artifact_tags: Vec<String>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportRecord {
    pub id: String,
    pub title: String,
    pub examiner: String,
    pub created_at: String,
    pub sections: Vec<ReportSection>,
    pub datasource_ids: Vec<String>,
    #[serde(default)]
    pub media_categories: Vec<i64>,
    #[serde(default)]
    pub artifact_tags: Vec<String>,
    /// Media files copied into the report's media folder.
    #[serde(default)]
    pub media_files: u64,
    pub counts: Vec<SectionCount>,
    pub size_bytes: u64,
    pub sha256: String,
    pub path: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionCount {
    pub section: ReportSection,
    pub rows: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportCatalog {
    pub datasources: Vec<ReportDatasource>,
    pub sections: Vec<SectionCount>,
    pub media_classifications: Vec<MediaClassificationOption>,
    pub artifact_tags: Vec<ArtifactTagOption>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaClassificationOption {
    pub value: i64,
    pub label: String,
    pub color: String,
    /// Classified media files with this category (all datasources).
    pub count: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactTagOption {
    pub name: String,
    /// Tagged artifact rows in the latest completed runs (all datasources).
    pub count: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportDatasource {
    pub id: String,
    pub name: String,
    pub source_type: String,
    pub path: String,
}

pub struct ReportCase {
    pub id: String,
    pub name: String,
    pub examiner: String,
    pub reference: String,
    pub description: String,
    pub created_at: String,
}

#[derive(Serialize)]
pub struct ReportLibrary {
    pub reports: Vec<ReportRecord>,
    pub warnings: Vec<String>,
}
