//! The MAS admin API: users and personal sessions (access tokens without a browser).

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::envfile::{Env, Secret};

pub struct Mas {
    http: reqwest::Client,
    base: String,
    bearer: Secret,
}

/// A personal session: its MAS id and the Matrix access token.
pub struct Personal {
    pub id: String,
    pub token: Secret,
}

impl Mas {
    pub async fn connect(env: &Env) -> Result<Mas> {
        let http = reqwest::Client::new();
        let response = http
            .post(format!("{}/oauth2/token", env.mas_url))
            .basic_auth(&env.admin_client_id, Some(env.admin_client_secret.expose()))
            .form(&[("grant_type", "client_credentials"), ("scope", "urn:mas:admin")])
            .send()
            .await
            .context("MAS token endpoint unreachable")?;
        if !response.status().is_success() {
            bail!("MAS admin token request failed: HTTP {}", response.status());
        }
        let body: Value = response.json().await?;
        let token = body["access_token"].as_str().context("MAS answered without an access token")?;
        Ok(Mas { http, base: env.mas_url.clone(), bearer: Secret::new(token) })
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<(u16, Value)> {
        let response = request.bearer_auth(self.bearer.expose()).send().await?;
        let status = response.status().as_u16();
        let body = response.json::<Value>().await.unwrap_or(Value::Null);
        Ok((status, body))
    }

    /// The MAS id of the user, created when missing (after a reset MAS has no users).
    pub async fn ensure_user(&self, username: &str) -> Result<String> {
        let url = format!("{}/api/admin/v1/users/by-username/{username}", self.base);
        let (status, body) = self.send(self.http.get(&url)).await?;
        if status == 200 {
            return body["data"]["id"].as_str().map(str::to_string).context("user without id");
        }
        if status != 404 {
            bail!("MAS user lookup for {username}: HTTP {status}");
        }
        let (status, body) = self.send(self.http.post(format!("{}/api/admin/v1/users", self.base)).json(&json!({ "username": username }))).await?;
        if status != 201 && status != 200 {
            bail!("MAS user creation for {username}: HTTP {status}: {}", body["errors"]);
        }
        body["data"]["id"].as_str().map(str::to_string).context("created user without id")
    }

    /// A personal session whose device is `device`. Without `expires_in` it does not expire.
    pub async fn personal_session(&self, user_id: &str, device: &str, expires_in: Option<u64>) -> Result<Personal> {
        let mut request = json!({
            "actor_user_id": user_id,
            "human_name": format!("matrix-seed {device}"),
            "scope": format!("urn:matrix:client:api:* urn:matrix:client:device:{device}"),
        });
        if let Some(seconds) = expires_in {
            request["expires_in"] = json!(seconds);
        }
        let (status, body) = self.send(self.http.post(format!("{}/api/admin/v1/personal-sessions", self.base)).json(&request)).await?;
        if status != 201 && status != 200 {
            bail!("MAS personal session for {device}: HTTP {status}: {}", body["errors"]);
        }
        let id = body["data"]["id"].as_str().context("session without id")?.to_string();
        let token = body["data"]["attributes"]["access_token"].as_str().context("session without token")?;
        Ok(Personal { id, token: Secret::new(token) })
    }

    /// Ends the session; MAS then deletes its device on the homeserver.
    pub async fn revoke(&self, session_id: &str) -> Result<()> {
        let url = format!("{}/api/admin/v1/personal-sessions/{session_id}/revoke", self.base);
        let (status, _) = self.send(self.http.post(url).json(&json!({}))).await?;
        if status != 200 && status != 204 {
            bail!("MAS revoke of {session_id}: HTTP {status}");
        }
        Ok(())
    }
}
