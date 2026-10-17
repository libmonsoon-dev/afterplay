use std::path::PathBuf;

#[derive(Debug, Clone)]
pub enum Location {
    File { url: String },
    Memory { url: String },
}

#[derive(Debug, Clone)]
pub struct Config {
    pub location: Location,
}

impl Config {
    pub fn new() -> anyhow::Result<Self> {
        let data_dir =
            dirs::data_dir().ok_or_else(|| anyhow::anyhow!("Failed to get data directory"))?;
        let path: PathBuf = data_dir.join("afterplay").join("afterplay.sqlite");
        Ok(Self {
            location: Location::File {
                url: format!("sqlite://{}", path.display()),
            },
        })
    }

    pub fn for_test() -> Self {
        let id = uuid::Uuid::new_v4();
        Self {
            location: Location::Memory {
                url: format!("file:mem_{id}?mode=memory&cache=shared"),
            },
        }
    }
}
