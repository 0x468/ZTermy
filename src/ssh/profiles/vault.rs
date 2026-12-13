use std::{fmt, fs, sync::Arc};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::{Authentication, Endpoint, Login, protection};
use crate::ssh::Credentials;

const KEY_ERROR: &str = "无法读取私钥，请检查文件或口令";

#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Protected(Arc<str>);

impl fmt::Debug for Protected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Protected")
    }
}

// The public catalog can be edited independently of the ciphertext. Bind
// authentication to its intended destination, but allow terminal settings to change.
#[derive(Serialize, Deserialize, PartialEq)]
struct Material {
    endpoint: Endpoint,
    auth: Authentication,
    secret: Zeroizing<String>,
    key: Option<Zeroizing<String>>,
}

impl Material {
    fn read(login: &Login, secret: Zeroizing<String>) -> Result<Self> {
        let key = login
            .key_path()
            .map(fs::read_to_string)
            .transpose()
            .context(KEY_ERROR)?
            .map(Zeroizing::new);
        Ok(Self {
            endpoint: login.endpoint.clone(),
            auth: login.auth.clone(),
            secret,
            key,
        })
    }

    fn seal(&self) -> Result<Protected> {
        let data = Zeroizing::new(serde_json::to_vec(self)?);
        let bytes = protection::protect(&data).context("Windows 无法加密连接凭据")?;
        Ok(Protected(hex::encode(bytes).into()))
    }

    fn open(login: &Login, blob: &Protected) -> Result<Self> {
        let bytes = hex::decode(blob.0.as_ref())?;
        let data = protection::unprotect(&bytes)?;
        let material: Self = serde_json::from_slice(&data)?;
        ensure!(
            material.endpoint == login.endpoint && material.auth == login.auth,
            "凭据与连接资料不匹配"
        );
        Ok(material)
    }

    fn credentials(mut self) -> Result<Credentials> {
        if let Some(key) = self.key.take() {
            let passphrase = (!self.secret.is_empty()).then(|| self.secret.as_str());
            let identity = russh::keys::decode_secret_key(&key, passphrase)
                .map_err(|_| anyhow::anyhow!(KEY_ERROR))?;
            Ok(Credentials::Key(Arc::new(identity)))
        } else {
            Ok(Credentials::Password(self.secret))
        }
    }
}

impl Login {
    // Keep only an encrypted snapshot for a later star click. The original
    // key file may change or disappear between authentication and saving.
    pub fn prepare(
        &mut self,
        secret: Zeroizing<String>,
        previous: Option<&Protected>,
    ) -> Result<Credentials> {
        if let Some(blob) = &self.protected {
            return Material::open(self, blob)
                .map_err(|_| anyhow::anyhow!("无法解密此连接，请重新填写凭据"))?
                .credentials();
        }
        let material = Material::read(self, secret)?;
        // Windows randomizes the ciphertext. Reuse the exact saved snapshot
        // when the user clicks Connect after saving the same form.
        let snapshot = match previous {
            Some(blob) if Material::open(self, blob).is_ok_and(|old| old == material) => {
                blob.clone()
            }
            _ => material.seal()?,
        };
        let credentials = material.credentials()?;
        self.protected = Some(snapshot);
        Ok(credentials)
    }

    pub fn save_fields(&mut self, before: Option<&Login>, secret: Zeroizing<String>) -> Result<()> {
        if let Some(old) = before
            && old.auth == self.auth
            && secret.is_empty()
        {
            if self.endpoint == old.endpoint {
                self.protected.clone_from(&old.protected);
            }
            return Ok(());
        }
        if self.key_path().is_some() || !secret.is_empty() {
            self.prepare(secret, None)?;
        }
        Ok(())
    }
}
