use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ssr", derive(diesel::expression::AsExpression))]
#[cfg_attr(feature = "ssr", diesel(sql_type = diesel::sql_types::Text))]
pub enum SettingsKey {
    GoogleClientId,
    GoogleClientSecret,
    AccessToken,
    RefreshToken,
    ExpiresAt,
    LastYoutubeSyncAt,
}

impl SettingsKey {
    /// Every key of the shared `settings` table, in display order.
    pub const ALL: &[Self] = &[
        Self::GoogleClientId,
        Self::GoogleClientSecret,
        Self::AccessToken,
        Self::RefreshToken,
        Self::ExpiresAt,
        Self::LastYoutubeSyncAt,
    ];

    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::GoogleClientId => "google_client_id",
            Self::GoogleClientSecret => "google_client_secret",
            Self::AccessToken => "access_token",
            Self::RefreshToken => "refresh_token",
            Self::ExpiresAt => "expires_at",
            Self::LastYoutubeSyncAt => "last_youtube_sync_at",
        }
    }
}

impl AsRef<str> for SettingsKey {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl std::fmt::Display for SettingsKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ssr", derive(diesel::expression::AsExpression))]
#[cfg_attr(feature = "ssr", diesel(sql_type = diesel::sql_types::Text))]
pub enum LocalSettingsKey {
    Socks5Proxy,
}

impl LocalSettingsKey {
    /// Every key of the local `local_settings` table, in display order.
    pub const ALL: &[Self] = &[Self::Socks5Proxy];

    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Socks5Proxy => "socks5_proxy",
        }
    }
}

impl AsRef<str> for LocalSettingsKey {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl std::fmt::Display for LocalSettingsKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(feature = "ssr")]
mod diesel_impls {
    use diesel::deserialize::{self, FromSql};
    use diesel::serialize::{self, IsNull, Output, ToSql};
    use diesel::sql_types::Text;
    use diesel::sqlite::{Sqlite, SqliteValue};

    use super::{LocalSettingsKey, SettingsKey};

    fn unknown_key(value: &str) -> Box<dyn std::error::Error + Send + Sync> {
        Box::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("unknown settings key: {value}"),
        ))
    }

    impl ToSql<Text, Sqlite> for SettingsKey {
        fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, Sqlite>) -> serialize::Result {
            out.set_value(self.as_str());
            Ok(IsNull::No)
        }
    }

    impl FromSql<Text, Sqlite> for SettingsKey {
        fn from_sql(bytes: SqliteValue<'_, '_, '_>) -> deserialize::Result<Self> {
            let value = <String as FromSql<Text, Sqlite>>::from_sql(bytes)?;
            match value.as_str() {
                "google_client_id" => Ok(Self::GoogleClientId),
                "google_client_secret" => Ok(Self::GoogleClientSecret),
                "access_token" => Ok(Self::AccessToken),
                "refresh_token" => Ok(Self::RefreshToken),
                "expires_at" => Ok(Self::ExpiresAt),
                "last_youtube_sync_at" => Ok(Self::LastYoutubeSyncAt),
                _ => Err(unknown_key(&value)),
            }
        }
    }

    impl ToSql<Text, Sqlite> for LocalSettingsKey {
        fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, Sqlite>) -> serialize::Result {
            out.set_value(self.as_str());
            Ok(IsNull::No)
        }
    }

    impl FromSql<Text, Sqlite> for LocalSettingsKey {
        fn from_sql(bytes: SqliteValue<'_, '_, '_>) -> deserialize::Result<Self> {
            let value = <String as FromSql<Text, Sqlite>>::from_sql(bytes)?;
            match value.as_str() {
                "socks5_proxy" => Ok(Self::Socks5Proxy),
                _ => Err(unknown_key(&value)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LocalSettingsKey, SettingsKey};

    #[test]
    fn shared_keys_serialize_to_their_database_names() {
        for key in SettingsKey::ALL {
            let json = serde_json::to_string(key).expect("serialize settings key");
            assert_eq!(json, format!("\"{}\"", key.as_str()));
            let parsed: SettingsKey =
                serde_json::from_str(&json).expect("deserialize settings key");
            assert_eq!(parsed, *key);
        }
    }

    #[test]
    fn local_keys_serialize_to_their_database_names() {
        for key in LocalSettingsKey::ALL {
            let json = serde_json::to_string(key).expect("serialize local settings key");
            assert_eq!(json, format!("\"{}\"", key.as_str()));
            let parsed: LocalSettingsKey =
                serde_json::from_str(&json).expect("deserialize local settings key");
            assert_eq!(parsed, *key);
        }
    }
}
