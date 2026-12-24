use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use anyhow::{anyhow, Context, Result};
use ring::{
    aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN},
    rand::{SecureRandom, SystemRandom},
};
use tempfile::NamedTempFile;

/// One encrypted secret on disk: the ciphertext file, the local key file, and the AEAD context.
/// The Garmin key keeps its original file names; other secrets (the Anthropic key) reuse this.
pub struct SecretFile {
    pub credential_file: &'static str,
    pub encryption_key_file: &'static str,
    pub context: &'static [u8],
    pub label: &'static str,
}

pub const GARMIN: SecretFile = SecretFile {
    credential_file: ".garmin-api-key.enc",
    encryption_key_file: ".garmin-encryption-key",
    context: b"FIT Dashboard Garmin API key v1",
    label: "Garmin API key",
};

#[cfg(all(feature = "web", not(feature = "tauri-app")))]
pub const ANTHROPIC: SecretFile = SecretFile {
    credential_file: ".anthropic-api-key.enc",
    encryption_key_file: ".anthropic-encryption-key",
    context: b"FIT Dashboard Anthropic API key v1",
    label: "Anthropic API key",
};

/// The Renpho report source: a share link opens health reports to anyone who has it.
pub const RENPHO_SOURCE: SecretFile = SecretFile {
    credential_file: ".renpho-source.enc",
    encryption_key_file: ".renpho-encryption-key",
    context: b"FIT Dashboard Renpho source v1",
    label: "Renpho link or folder",
};

pub fn exists(directory: &Path) -> Result<bool> {
    GARMIN.exists(directory)
}

pub fn save(directory: &Path, api_key: &str) -> Result<()> {
    GARMIN.save(directory, api_key)
}

pub fn load(directory: &Path) -> Result<String> {
    GARMIN.load(directory)
}

pub fn remove(directory: &Path) -> Result<()> {
    GARMIN.remove(directory)
}

impl SecretFile {
pub fn exists(&self, directory: &Path) -> Result<bool> {
    directory
        .join(self.credential_file)
        .try_exists()
        .with_context(|| format!("Could not check for the saved {}", self.label))
}

pub fn save(&self, directory: &Path, api_key: &str) -> Result<()> {
    let rng = SystemRandom::new();
    let key_path = directory.join(self.encryption_key_file);
    if !key_path.try_exists()? {
        let mut key = [0; 32];
        fill_random(&rng, &mut key)?;
        match write_temp(directory, &key)?.persist_noclobber(&key_path) {
            Ok(_) => (),
            Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(err) => return Err(err.into()),
        }
    }

    let key = read_encryption_key(directory, self.encryption_key_file)?;
    let mut nonce = [0; NONCE_LEN];
    fill_random(&rng, &mut nonce)?;
    let mut encrypted = api_key.as_bytes().to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(self.context),
        &mut encrypted,
    )
    .map_err(|_| anyhow!("Could not encrypt the {}", self.label))?;
    let mut contents = nonce.to_vec();
    contents.extend(encrypted);
    write_temp(directory, &contents)?.persist(directory.join(self.credential_file))?;
    Ok(())
}

pub fn load(&self, directory: &Path) -> Result<String> {
    let mut contents = match fs::read(directory.join(self.credential_file)) {
        Ok(contents) => contents,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(anyhow!("Save a {} first", self.label));
        }
        Err(err) => return Err(err).with_context(|| format!("Could not read the saved {}", self.label)),
    };
    let (nonce, ciphertext) = contents
        .split_at_mut_checked(NONCE_LEN)
        .with_context(|| format!("The saved {} is damaged. Save the key again", self.label))?;
    let nonce = Nonce::try_assume_unique_for_key(nonce)
        .map_err(|_| anyhow!("The saved {} is damaged. Save the key again", self.label))?;
    let plaintext = read_encryption_key(directory, self.encryption_key_file)?
        .open_in_place(nonce, Aad::from(self.context), ciphertext)
        .map_err(|_| anyhow!("Could not decrypt the saved {}. Save the key again", self.label))?;
    Ok(std::str::from_utf8(plaintext)
        .with_context(|| format!("The saved {} is damaged. Save the key again", self.label))?
        .to_owned())
}

pub fn remove(&self, directory: &Path) -> Result<()> {
    match fs::remove_file(directory.join(self.credential_file)) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("Could not remove the saved {}", self.label)),
    }
}
}

fn read_encryption_key(directory: &Path, file: &str) -> Result<LessSafeKey> {
    let bytes = fs::read(directory.join(file))
        .context("Could not read the local encryption key")?;
    let key = UnboundKey::new(&AES_256_GCM, &bytes)
        .map_err(|_| anyhow!("The local encryption key is damaged"))?;
    Ok(LessSafeKey::new(key))
}

fn write_temp(directory: &Path, contents: &[u8]) -> io::Result<NamedTempFile> {
    // NamedTempFile creates files with mode 0600 on Unix.
    let mut file = NamedTempFile::new_in(directory)?;
    file.write_all(contents)?;
    file.as_file().sync_all()?;
    Ok(file)
}

fn fill_random(rng: &SystemRandom, bytes: &mut [u8]) -> Result<()> {
    rng.fill(bytes)
        .map_err(|_| anyhow!("Could not generate secure random data"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_key_is_encrypted_and_can_be_replaced_or_removed() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let directory = directory.path();
        let api_key = "example-garmin-api-key";
        save(directory, api_key)?;
        assert_eq!(load(directory)?, api_key);
        let mut stored = fs::read(directory.join(GARMIN.credential_file))?;
        assert!(!stored
            .windows(api_key.len())
            .any(|bytes| bytes == api_key.as_bytes()));
        let last = stored.last_mut().unwrap();
        *last ^= 1;
        fs::write(directory.join(GARMIN.credential_file), stored)?;
        assert!(load(directory).is_err());
        save(directory, "replacement-key")?;
        assert_eq!(load(directory)?, "replacement-key");
        remove(directory)?;
        assert!(!exists(directory)?);
        Ok(())
    }

    #[test]
    fn anthropic_key_is_stored_separately_from_the_garmin_key() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let directory = directory.path();
        save(directory, "garmin-key")?;
        ANTHROPIC.save(directory, "anthropic-key")?;
        assert_eq!(load(directory)?, "garmin-key");
        assert_eq!(ANTHROPIC.load(directory)?, "anthropic-key");
        ANTHROPIC.remove(directory)?;
        assert!(!ANTHROPIC.exists(directory)? && exists(directory)?);
        Ok(())
    }
}
