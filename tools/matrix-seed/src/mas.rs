//! The MAS admin API: users and personal sessions (access tokens without a browser).

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use std::collections::BTreeMap;

use crate::envfile::{Env, Login, Secret};

/// Where the sessions of the test users come from: the MAS admin API (the homelab stack), or the homeserver's own password login (the local
/// stack of `tests/matrix-env`, DEV-178: `passwords` is then set, by user name on the server, and `base` is the homeserver).
pub struct Mas {
    http: reqwest::Client,
    base: String,
    bearer: Secret,
    passwords: Option<BTreeMap<String, Secret>>,
}

/// A personal session: its MAS id and the Matrix access token. With the password login the id is the access token itself (what `revoke` needs).
pub struct Personal {
    pub id: String,
    pub token: Secret,
}

impl Mas {
    pub async fn connect(env: &Env) -> Result<Mas> {
        let (mas_url, admin_client_id, admin_client_secret) = match &env.login {
            Login::Mas { url, admin_client_id, admin_client_secret } => (url, admin_client_id, admin_client_secret),
            Login::Password { passwords } => {
                let by_user = env.users.iter().filter_map(|(name, localpart)| passwords.get(name).map(|p| (localpart.clone(), p.clone()))).collect();
                return Ok(Mas { http: reqwest::Client::new(), base: env.homeserver.clone(), bearer: Secret::new(""), passwords: Some(by_user) });
            }
        };
        let http = reqwest::Client::new();
        let response = http
            .post(format!("{mas_url}/oauth2/token"))
            .basic_auth(admin_client_id, Some(admin_client_secret.expose()))
            .form(&[("grant_type", "client_credentials"), ("scope", "urn:mas:admin")])
            .send()
            .await
            .context("MAS token endpoint unreachable")?;
        if !response.status().is_success() {
            bail!("MAS admin token request failed: HTTP {}", response.status());
        }
        let body: Value = response.json().await?;
        let token = body["access_token"].as_str().context("MAS answered without an access token")?;
        Ok(Mas { http, base: mas_url.clone(), bearer: Secret::new(token), passwords: None })
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<(u16, Value)> {
        let response = request.bearer_auth(self.bearer.expose()).send().await?;
        let status = response.status().as_u16();
        let body = response.json::<Value>().await.unwrap_or(Value::Null);
        Ok((status, body))
    }

    /// The MAS id of the user, created when missing (after a reset MAS has no users).
    pub async fn ensure_user(&self, username: &str) -> Result<String> {
        if self.passwords.is_some() {
            // the local stack made its users (the shared secret, matrix-env.sh up); a missing one fails at the login
            return Ok(username.to_string());
        }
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
        if let Some(passwords) = &self.passwords {
            let password = passwords.get(user_id).with_context(|| format!("no password for {user_id} in the test-values file"))?;
            let login = json!({"type": "m.login.password", "identifier": {"type": "m.id.user", "user": user_id}, "password": password.expose(), "device_id": device, "initial_device_display_name": format!("matrix-seed {device}")});
            let response = self.http.post(format!("{}/_matrix/client/v3/login", self.base)).json(&login).send().await.context("the homeserver is unreachable")?;
            let status = response.status().as_u16();
            let answer = response.json::<Value>().await.unwrap_or(Value::Null);
            if status != 200 {
                bail!("login of {user_id} for {device}: HTTP {status}: {}", answer["errcode"]);
            }
            let token = answer["access_token"].as_str().context("the login gave no access token")?;
            return Ok(Personal { id: token.to_string(), token: Secret::new(token) });
        }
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
        if self.passwords.is_some() {
            // the id of a password login is its access token: the homeserver's logout ends that device
            let response = self.http.post(format!("{}/_matrix/client/v3/logout", self.base)).bearer_auth(session_id).json(&json!({})).send().await?;
            if !response.status().is_success() {
                bail!("logout of a seeding device: HTTP {}", response.status());
            }
            return Ok(());
        }
        let url = format!("{}/api/admin/v1/personal-sessions/{session_id}/revoke", self.base);
        let (status, _) = self.send(self.http.post(url).json(&json!({}))).await?;
        if status != 200 && status != 204 {
            bail!("MAS revoke of {session_id}: HTTP {status}");
        }
        Ok(())
    }
}
