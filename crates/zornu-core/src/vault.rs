//! 本机一次性录入及系统密钥库。SQLite 仅保存服务定义和校验状态。
use std::{
    collections::{BTreeMap, HashMap},
    net::IpAddr,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use reqwest::{
    Url,
    header::{AUTHORIZATION, HeaderName},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use thiserror::Error;
use tokio::sync::oneshot;
use zeroize::Zeroizing;
use zornu_types::{
    Auth, CredentialDefinition, CredentialHandshake, CredentialReceipt, CredentialStatus,
};

use crate::db;

pub type SecretFields = BTreeMap<String, Zeroizing<String>>;
type Result<T> = std::result::Result<T, VaultError>;
const TTL: Duration = Duration::from_secs(300);

#[derive(Debug, Error)]
pub enum VaultError {
    #[error(transparent)]
    Database(#[from] db::DbError),
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error("凭据元数据格式错误")]
    Encoding(#[from] serde_json::Error),
    #[error("系统密钥库不可用：{0}")]
    Keyring(#[from] keyring::Error),
    #[error("凭据录入随机数不可用")]
    Entropy,
    #[error("凭据服务未定义")]
    UnknownProvider,
    #[error("凭据定义或输入字段不符合服务约定")]
    InvalidFields,
    #[error("录入链接无效、已消费或已过期")]
    Expired,
    #[error("凭据服务定义已更改，请重新发起录入")]
    Changed,
    #[error("凭据连接验证失败")]
    Handshake,
    #[error("凭据尚未配置")]
    Unconfigured,
    #[error("本机凭据录入失败或已关闭")]
    Submission,
    #[error("凭据录入状态不可用")]
    Unavailable,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

struct Ticket {
    definition: CredentialDefinition,
    expires: Instant,
    sender: oneshot::Sender<std::result::Result<CredentialReceipt, ()>>,
}

pub struct PendingPrompt {
    pub nonce: String,
    expires: Instant,
    receiver: oneshot::Receiver<std::result::Result<CredentialReceipt, ()>>,
}

impl PendingPrompt {
    pub async fn wait(self) -> Result<CredentialReceipt> {
        tokio::time::timeout_at(self.expires.into(), self.receiver)
            .await
            .map_err(|_| VaultError::Expired)?
            .map_err(|_| VaultError::Submission)?
            .map_err(|_| VaultError::Submission)
    }
}

pub struct Vault {
    home: PathBuf,
    tickets: Mutex<HashMap<String, Ticket>>,
}

impl Vault {
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.to_owned(),
            tickets: Mutex::new(HashMap::new()),
        }
    }

    pub fn define(&self, def: &CredentialDefinition) -> Result<CredentialReceipt> {
        validate(def)?;
        let mut db = db::open_in(&self.home)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let status = match lookup(&tx, &def.provider)? {
            Some((previous, status)) if previous == *def => status,
            _ => {
                tx.execute(
                    "INSERT INTO credential_providers(provider,display_name,fields_schema,handshake_spec)
                    VALUES(?1,?2,?3,?4) ON CONFLICT(provider) DO UPDATE SET display_name=excluded.display_name,
                    fields_schema=excluded.fields_schema,handshake_spec=excluded.handshake_spec,
                    status='unconfigured',last_checked_at=NULL",
                    params![def.provider, def.display_name, serde_json::to_string(&def.fields)?,
                        def.handshake.as_ref().map(serde_json::to_string).transpose()?])?;
                CredentialStatus::Unconfigured
            }
        };
        tx.commit()?;
        Ok(CredentialReceipt { status })
    }

    pub fn begin(&self, provider: &str) -> Result<PendingPrompt> {
        let (definition, _) =
            lookup(&db::open_in(&self.home)?, provider)?.ok_or(VaultError::UnknownProvider)?;
        let mut random = [0u8; 32];
        getrandom::fill(&mut random).map_err(|_| VaultError::Entropy)?;
        let nonce = blake3::hash(&random).to_hex().to_string();
        let (sender, receiver) = oneshot::channel();
        let now = Instant::now();
        let expires = now + TTL;
        let mut tickets = self.tickets.lock().map_err(|_| VaultError::Unavailable)?;
        tickets.retain(|_, ticket| ticket.expires > now && !ticket.sender.is_closed());
        tickets.insert(
            nonce.clone(),
            Ticket {
                definition,
                expires,
                sender,
            },
        );
        Ok(PendingPrompt {
            nonce,
            expires,
            receiver,
        })
    }

    pub fn form(&self, nonce: &str) -> Result<CredentialDefinition> {
        let tickets = self.tickets.lock().map_err(|_| VaultError::Unavailable)?;
        let ticket = tickets
            .get(nonce)
            .filter(|t| t.expires > Instant::now() && !t.sender.is_closed())
            .ok_or(VaultError::Expired)?;
        // Keep the original ticket intact for the submit-time definition comparison.
        let mut definition = ticket.definition.clone();
        if let Some(spec) = &mut definition.handshake {
            spec.url = handshake_url(&spec.url)?.into();
        }
        Ok(definition)
    }

    pub async fn submit(&self, nonce: &str, fields: SecretFields) -> Result<CredentialReceipt> {
        let ticket = self
            .tickets
            .lock()
            .map_err(|_| VaultError::Unavailable)?
            .remove(nonce)
            .filter(|t| t.expires > Instant::now() && !t.sender.is_closed())
            .ok_or(VaultError::Expired)?;
        let result = self.save(&ticket, fields).await;
        // 客户端在用户提交后也可以关闭；凭据写入结果仍会回到本机表单。
        let _ = ticket.sender.send(result.as_ref().copied().map_err(|_| ()));
        result
    }

    async fn save(&self, ticket: &Ticket, fields: SecretFields) -> Result<CredentialReceipt> {
        let def = &ticket.definition;
        if fields.len() != def.fields.len()
            || def
                .fields
                .iter()
                .any(|f| fields.get(f).is_none_or(|value| value.is_empty()))
        {
            return Err(VaultError::InvalidFields);
        }
        let mut db = db::open_in(&self.home)?;
        ensure_current(&db, def)?;
        let status = if let Some(spec) = &def.handshake {
            if !verify(spec, &fields[&spec.field]).await? {
                db.execute("UPDATE credential_providers SET status='invalid',last_checked_at=unixepoch()
                    WHERE provider=?1 AND status IN ('unconfigured','invalid') AND handshake_spec=?2",
                    params![def.provider,serde_json::to_string(spec)?])?;
                return Err(VaultError::Handshake);
            }
            CredentialStatus::Verified
        } else {
            CredentialStatus::Configured
        };
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_current(&tx, def)?;
        if ticket.expires <= Instant::now() || ticket.sender.is_closed() {
            return Err(VaultError::Expired);
        }
        let secret = Zeroizing::new(serde_json::to_vec(&fields)?);
        entry(&self.home, &def.provider)?.set_secret(&secret)?;
        tx.execute("UPDATE credential_providers SET status=?2,last_checked_at=unixepoch() WHERE provider=?1",
            params![def.provider,if status == CredentialStatus::Verified { "verified" } else { "configured" }])?;
        tx.commit()?;
        Ok(CredentialReceipt { status })
    }

    /// 列出已登记的服务定义与校验状态，供本机工作台展示；不读取系统密钥库。
    pub fn providers(&self) -> Result<Vec<(CredentialDefinition, CredentialStatus)>> {
        let db = db::open_in(&self.home)?;
        let mut statement =
            db.prepare("SELECT provider FROM credential_providers ORDER BY provider")?;
        let names = statement
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        names
            .iter()
            .map(|name| lookup(&db, name)?.ok_or(VaultError::UnknownProvider))
            .collect()
    }

    pub fn credentials(&self, auth: &Auth) -> Result<SecretFields> {
        let mut db = db::open_in(&self.home)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (_, status) = lookup(&tx, &auth.provider)?.ok_or(VaultError::UnknownProvider)?;
        if matches!(
            status,
            CredentialStatus::Unconfigured | CredentialStatus::Invalid
        ) {
            return Err(VaultError::Unconfigured);
        }
        let bytes = Zeroizing::new(entry(&self.home, &auth.provider)?.get_secret()?);
        let mut stored: SecretFields = serde_json::from_slice(&bytes)?;
        let mut env = SecretFields::new();
        for (field, name) in &auth.env_map {
            if !name.strip_prefix("ZORNU_CRED_").is_some_and(identifier) || env.contains_key(name) {
                return Err(VaultError::InvalidFields);
            }
            env.insert(
                name.clone(),
                stored.remove(field).ok_or(VaultError::InvalidFields)?,
            );
        }
        tx.commit()?;
        Ok(env)
    }
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn validate(def: &CredentialDefinition) -> Result<()> {
    if def.provider.is_empty()
        || def.display_name.trim().is_empty()
        || def.fields.is_empty()
        || def.fields.iter().any(|f| !identifier(f))
        || def
            .fields
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            != def.fields.len()
    {
        return Err(VaultError::InvalidFields);
    }
    if let Some(spec) = &def.handshake {
        let url = handshake_url(&spec.url)?;
        let local = url.host_str().is_some_and(|host| {
            host.trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        });
        if !(url.scheme() == "https" || url.scheme() == "http" && local)
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || !def.fields.contains(&spec.field)
            || HeaderName::from_bytes(spec.header.as_bytes()).is_err()
        {
            return Err(VaultError::InvalidFields);
        }
    }
    Ok(())
}

fn handshake_url(raw: &str) -> Result<Url> {
    let mut url = Url::parse(raw).map_err(|_| VaultError::InvalidFields)?;
    url.set_fragment(None);
    Ok(url)
}

async fn verify(spec: &CredentialHandshake, secret: &str) -> Result<bool> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| VaultError::Handshake)?;
    let request = client.get(handshake_url(&spec.url)?);
    let request = if spec.header.eq_ignore_ascii_case(AUTHORIZATION.as_str()) {
        request.bearer_auth(secret)
    } else {
        let mut value =
            reqwest::header::HeaderValue::from_str(secret).map_err(|_| VaultError::Handshake)?;
        value.set_sensitive(true);
        request.header(&spec.header, value)
    };
    request
        .send()
        .await
        .map(|r| r.status().is_success())
        .map_err(|_| VaultError::Handshake)
}

fn entry(home: &Path, provider: &str) -> Result<keyring::Entry> {
    let dir = dunce::canonicalize(home)?;
    let namespace = blake3::hash(dir.as_os_str().as_encoded_bytes());
    Ok(keyring::Entry::new(
        &format!("ZORNU-{namespace}"),
        provider,
    )?)
}

fn lookup(
    db: &Connection,
    provider: &str,
) -> Result<Option<(CredentialDefinition, CredentialStatus)>> {
    let row: Option<(String,String,Option<String>,String)> = db.query_row(
        "SELECT display_name,fields_schema,handshake_spec,status FROM credential_providers WHERE provider=?",
        [provider], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
    row.map(|(display_name, fields, handshake, status)| {
        Ok((
            CredentialDefinition {
                provider: provider.to_owned(),
                display_name,
                fields: serde_json::from_str(&fields)?,
                handshake: handshake.as_deref().map(serde_json::from_str).transpose()?,
            },
            serde_json::from_value(serde_json::Value::String(status))?,
        ))
    })
    .transpose()
}

fn ensure_current(db: &Connection, expected: &CredentialDefinition) -> Result<()> {
    if lookup(db, &expected.provider)?.is_none_or(|(def, _)| def != *expected) {
        return Err(VaultError::Changed);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
