//! Lists and downloads files from an iCloud Drive folder shared with "anyone with the link".
//! Apple does not document this web API (it is what icloud.com itself calls), so every reply is
//! checked and any change on Apple's side ends in a plain error. No Apple sign-in is ever used.

use std::{collections::HashSet, time::Duration};

use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{Client, Url};
use serde_json::{json, Value};

const BASE_URL: &str = "https://ckdatabasews.icloud.com";
const DATABASE: &str = "/database/1/com.apple.clouddocs/production/shared/changes/zone";
const RESOLVE: &str = "/database/1/com.apple.cloudkit/production/public/records/resolve";
const MAX_PAGES: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub struct SharedFile {
    /// Changes when the file's contents change, so an edited file counts as new.
    pub key: String,
    /// File name with its extension.
    pub name: String,
    pub size: u64,
    url: String,
}

#[derive(Debug)]
pub struct SharedFolder {
    pub title: String,
    pub files: Vec<SharedFile>,
}

pub struct ICloud {
    client: Client,
    base_url: String,
}

/// The share ID in `https://www.icloud.com/iclouddrive/<id>#Name`, or None if it is not such a link.
pub fn share_id(link: &str) -> Option<String> {
    let url = Url::parse(link.trim()).ok()?;
    if url.scheme() != "https" || !matches!(url.host_str(), Some("www.icloud.com" | "icloud.com")) {
        return None;
    }
    let mut parts = url.path_segments()?;
    let id = (parts.next()? == "iclouddrive").then(|| parts.next())??;
    let valid = !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    valid.then(|| id.to_string())
}

impl ICloud {
    pub fn new() -> Result<Self> {
        Self::with_base_url(BASE_URL)
    }

    pub fn with_base_url(base_url: &str) -> Result<Self> {
        let client = Client::builder()
            .https_only(base_url.starts_with("https://"))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(120))
            .build()
            .context("Could not start the iCloud client")?;
        Ok(Self { client, base_url: base_url.to_string() })
    }

    /// Addresses come from Apple's replies; only follow the ones that stay with Apple.
    fn trusted(&self, address: &str) -> Result<Url> {
        let url = Url::parse(address).context("iCloud sent an invalid address")?;
        let host = url.host_str().unwrap_or_default();
        let apple = url.scheme() == "https" && (host.ends_with(".icloud.com") || host.ends_with(".icloud-content.com"));
        ensure!(apple || address.starts_with(&format!("{}/", self.base_url)), "iCloud sent an unexpected address");
        Ok(url)
    }

    async fn post(&self, url: Url, body: &Value) -> Result<Value> {
        let response = self
            .client
            .post(url)
            .header("Origin", "https://www.icloud.com")
            .json(body)
            .send()
            .await
            .map_err(|e| e.without_url())
            .context("Could not reach iCloud. Check your internet connection")?;
        let status = response.status();
        ensure!(status.is_success(), "iCloud refused the request ({status})");
        response.json().await.map_err(|e| e.without_url()).context("iCloud sent an unreadable reply")
    }

    /// Every file in the shared folder, including its subfolders.
    pub async fn list(&self, share_id: &str) -> Result<SharedFolder> {
        let url = self.trusted(&format!("{}{RESOLVE}", self.base_url))?;
        let reply = self.post(url, &json!({ "shortGUIDs": [{ "value": share_id }] })).await?;
        let share = &reply["results"][0];
        ensure!(
            share["share"].is_object(),
            "iCloud could not find that shared folder. Check the link, or whether sharing was stopped"
        );
        let access = &share["anonymousPublicAccess"];
        let (Some(token), Some(partition)) = (access["token"].as_str(), access["databasePartition"].as_str()) else {
            bail!("This folder needs an Apple sign-in. In iCloud, set who can access it to \"Anyone with the link\"");
        };
        ensure!(
            share["share"]["fields"]["cloudkit.type"]["value"] == "com.apple.folder",
            "That link is a single file. Share the folder that holds the files instead"
        );
        let title = share["share"]["fields"]["cloudkit.title"]["value"].as_str().unwrap_or("iCloud").to_string();

        let mut url = self.trusted(&format!("{partition}{DATABASE}"))?;
        url.query_pairs_mut().append_pair("remapEnums", "true").append_pair("publicAccessAuthToken", token);
        let mut files = Vec::new();
        let mut seen = HashSet::new();
        let mut sync_token = Value::Null;
        for _ in 0..MAX_PAGES {
            let mut zone = json!({ "zoneID": share["zoneID"], "resultsLimit": 200 });
            if !sync_token.is_null() {
                zone["syncToken"] = sync_token;
            }
            let reply = self.post(url.clone(), &json!({ "zones": [zone] })).await?;
            let page = &reply["zones"][0];
            let records = page["records"].as_array().context("iCloud did not list the folder")?;
            files.extend(records.iter().filter_map(shared_file).filter(|f| seen.insert(f.key.clone())));
            if page["moreComing"] != true {
                return Ok(SharedFolder { title, files });
            }
            sync_token = page["syncToken"].clone();
        }
        bail!("That iCloud folder has too many files to list")
    }

    pub async fn download(&self, file: &SharedFile, max_bytes: u64) -> Result<Vec<u8>> {
        ensure!(file.size <= max_bytes, "The file is too large ({} MB)", file.size / 1_000_000);
        let mut response = self
            .client
            .get(self.trusted(&file.url)?)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            // The address itself grants access to the file, so keep it out of messages and logs.
            .map_err(|e| e.without_url())
            .context("Could not download the file from iCloud")?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| e.without_url()).context("The iCloud download was interrupted")? {
            bytes.extend_from_slice(&chunk);
            ensure!(bytes.len() as u64 <= file.size, "iCloud sent more data than expected");
        }
        ensure!(bytes.len() as u64 == file.size, "The iCloud download was incomplete");
        Ok(bytes)
    }
}

/// Files are the "content" records; folders and share details are other record types.
fn shared_file(record: &Value) -> Option<SharedFile> {
    if record["recordType"] != "content" || record["deleted"] == true {
        return None;
    }
    let fields = &record["fields"];
    let text = |name: &str| fields[name]["value"].as_str();
    let stem = String::from_utf8(STANDARD.decode(text("encryptedBasename")?).ok()?).ok()?;
    let content = &fields["fileContent"]["value"];
    let name = match text("extension") {
        Some(ext) if !ext.is_empty() => format!("{stem}.{ext}"),
        _ => stem,
    };
    Some(SharedFile {
        key: format!("icloud:{}:{}", record["recordName"].as_str()?, content["fileChecksum"].as_str()?),
        url: content["downloadURL"].as_str()?.replace("${f}", "file"),
        size: content["size"].as_u64()?,
        name,
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use axum::{routing::{get, post}, Json, Router};

    /// A fake iCloud share holding `files` (name without extension, extension, contents).
    pub async fn fake_icloud(files: Vec<(&'static str, &'static str, Vec<u8>)>, public: bool) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let mut resolved = json!({
            "zoneID": { "zoneName": "com.apple.CloudDocs" },
            "share": { "fields": { "cloudkit.type": { "value": "com.apple.folder" }, "cloudkit.title": { "value": "Reports" } } },
        });
        if public {
            resolved["anonymousPublicAccess"] = json!({ "token": "a+b/c=", "databasePartition": base });
        }
        let mut records = vec![json!({ "recordType": "structure", "recordName": "directory/1", "fields": {} })];
        let mut app = Router::new();
        for (i, (name, ext, bytes)) in files.into_iter().enumerate() {
            records.push(json!({ "recordType": "content", "recordName": format!("documentContent/{i}"), "fields": {
                "encryptedBasename": { "value": STANDARD.encode(name) },
                "extension": { "value": ext },
                "fileContent": { "value": { "fileChecksum": format!("sum{i}"), "size": bytes.len(),
                    "downloadURL": format!("{base}/dl/{i}/${{f}}") } },
            }}));
            app = app.route(&format!("/dl/{i}/file"), get(move || { let b = bytes.clone(); async move { b } }));
        }
        // Two pages, split after the first record.
        let app = app
            .route(RESOLVE, post(move || { let r = resolved.clone(); async move { Json(json!({ "results": [r] })) } }))
            .route(DATABASE, post(move |Json(body): Json<Value>| {
                let records = records.clone();
                async move {
                    let second = body["zones"][0]["syncToken"] == "page2";
                    let page = if second { &records[1..] } else { &records[..1] };
                    Json(json!({ "zones": [{ "records": page, "moreComing": !second, "syncToken": "page2" }] }))
                }
            }));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        base
    }

    #[test]
    fn accepts_only_icloud_drive_links() {
        assert_eq!(share_id(" https://www.icloud.com/iclouddrive/0aB-c_9#Reports "), Some("0aB-c_9".into()));
        for bad in [
            "https://www.icloud.com/iclouddrive/",
            "https://www.icloud.com/photos/0aBc",
            "http://www.icloud.com/iclouddrive/0aBc",
            "https://www.icloud.com.evil.example/iclouddrive/0aBc",
            "https://evil.example/iclouddrive/0aBc",
            "/Users/me/Reports",
        ] {
            assert_eq!(share_id(bad), None, "{bad}");
        }
    }

    #[tokio::test]
    async fn lists_every_page_and_downloads_a_file() -> Result<()> {
        let base = fake_icloud(vec![("12-3 report", "pdf", b"one".to_vec()), ("notes", "", b"two".to_vec())], true).await;
        let icloud = ICloud::with_base_url(&base)?;
        let folder = icloud.list("abc").await?;
        assert_eq!(folder.title, "Reports");
        assert_eq!(folder.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["12-3 report.pdf", "notes"]);
        assert_eq!(folder.files[0].key, "icloud:documentContent/0:sum0");
        assert_eq!(icloud.download(&folder.files[0], 10).await?, b"one");
        assert!(icloud.download(&folder.files[0], 2).await.unwrap_err().to_string().contains("too large"));
        Ok(())
    }

    #[tokio::test]
    async fn invite_only_folders_say_what_to_change() -> Result<()> {
        let base = fake_icloud(vec![], false).await;
        let error = ICloud::with_base_url(&base)?.list("abc").await.unwrap_err();
        assert!(error.to_string().contains("Anyone with the link"), "{error}");
        Ok(())
    }

    #[test]
    fn never_follows_an_address_outside_apple() -> Result<()> {
        let icloud = ICloud::new()?;
        assert!(icloud.trusted("https://p110-ckdatabasews.icloud.com:443/x").is_ok());
        assert!(icloud.trusted("https://cvws.icloud-content.com/B/x").is_ok());
        for bad in ["http://cvws.icloud-content.com/x", "https://icloud.com.evil.example/x", "https://127.0.0.1/x"] {
            assert!(icloud.trusted(bad).is_err(), "{bad}");
        }
        Ok(())
    }
}
