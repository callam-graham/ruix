//! The few calls of Cloudflare's API (v4) DNS-01 needs: find a domain's
//! zone, add a TXT record, delete it. The token needs only Zone:DNS:Edit
//! on the zones concerned (and Zone:Zone:Read to find them).

use serde_json::{Value, json};

pub const API: &str = "https://api.cloudflare.com/client/v4";

pub struct Cloudflare {
    http: reqwest::Client,
    api: String,
    token: String,
}

/// A record created: its zone and its ID.
#[derive(Clone, Debug)]
pub struct Record {
    zone: String,
    id: String,
}

impl Cloudflare {
    pub fn new(http: reqwest::Client, api: &str, token: String) -> Self {
        Self {
            http,
            api: api.trim_end_matches('/').to_owned(),
            token,
        }
    }

    async fn call(&self, request: reqwest::RequestBuilder) -> Result<Value, String> {
        let response = request
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(|e| format!("Cloudflare: {e}"))?;
        let status = response.status();
        let body: Value = response
            .json()
            .await
            .map_err(|e| format!("Cloudflare: {status}: {e}"))?;
        if !status.is_success() || body["success"] != json!(true) {
            let errors = body["errors"].to_string();
            return Err(format!("Cloudflare: {status}: {errors}"));
        }
        Ok(body)
    }

    /// The zone holding `name`: the longest of its parent domains that is
    /// a zone of the account.
    pub async fn zone(&self, name: &str) -> Result<String, String> {
        let labels: Vec<&str> = name.split('.').collect();
        for start in 0..labels.len().saturating_sub(1) {
            let candidate = labels[start..].join(".");
            let body = self
                .call(
                    self.http
                        .get(format!("{}/zones", self.api))
                        .query(&[("name", candidate.as_str())]),
                )
                .await?;
            if let Some(id) = body["result"][0]["id"].as_str() {
                return Ok(id.to_owned());
            }
        }
        Err(format!("Cloudflare: no zone of this token holds {name}"))
    }

    pub async fn create_txt(&self, name: &str, value: &str) -> Result<Record, String> {
        let zone = self.zone(name).await?;
        let body = self
            .call(
                self.http
                    .post(format!("{}/zones/{zone}/dns_records", self.api))
                    .json(&json!({"type": "TXT", "name": name, "content": value, "ttl": 120})),
            )
            .await?;
        let id = body["result"]["id"]
            .as_str()
            .ok_or("Cloudflare: no record ID in the reply")?
            .to_owned();
        Ok(Record { zone, id })
    }

    pub async fn delete(&self, record: &Record) -> Result<(), String> {
        self.call(self.http.delete(format!(
            "{}/zones/{}/dns_records/{}",
            self.api, record.zone, record.id
        )))
        .await
        .map(|_| ())
    }
}
