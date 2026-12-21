use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct DrivePlace {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) detail: &'static str,
}

#[derive(Serialize)]
pub(crate) struct SharePlace {
    pub(crate) name: String,
    pub(crate) path: Option<String>,
    pub(crate) detail: &'static str,
}

#[derive(Default, Serialize)]
pub(crate) struct StoragePlaces {
    pub(crate) drives: Vec<DrivePlace>,
    pub(crate) shares: Vec<SharePlace>,
}
