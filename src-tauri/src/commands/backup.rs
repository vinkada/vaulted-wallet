use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use zeroize::Zeroizing;

use crate::{
    chrono_like_timestamp, map_wallet_info, vaulted_data_dir, PendingBackupImport, WalletInfo,
    ZeroizingPassword,
};

pub(crate) const BACKUP_MAGIC_V2: &[u8; 8] = b"VAULTED2";
pub(crate) const BACKUP_M_COST_KIB: u32 = 32 * 1024;
pub(crate) const BACKUP_T_COST: u32 = 2;
pub(crate) const BACKUP_P_COST: u32 = 1;
const MAX_BACKUP_M_COST_KIB: u32 = 128 * 1024;
const MAX_BACKUP_T_COST: u32 = 6;
const MAX_BACKUP_P_COST: u32 = 4;
pub(crate) const BACKUP_SALT_LEN: usize = 32;
pub(crate) const BACKUP_NONCE_LEN: usize = 12;

fn backup_output_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .map(|path| path.join("com.vaulted.app").join("backups"))
        .unwrap_or_else(|| vaulted_data_dir().join("backups"))
}

#[tauri::command]
pub(crate) async fn export_encrypted_phrase(
    phrase: String,
    pin: ZeroizingPassword,
    wallet_name: Option<String>,
    _app_handle: tauri::AppHandle,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let phrase = Zeroizing::new(phrase);
        let pin = pin.into_inner();
        let wallet_name = wallet_name.unwrap_or_else(|| "Main Wallet".to_owned());
        let encrypted = encrypt_backup_blob(&phrase, &wallet_name, &pin)?;
        let output_dir = backup_output_dir();
        std::fs::create_dir_all(&output_dir).map_err(|err| err.to_string())?;
        let output_path = output_dir.join(format!(
            "vaulted-backup-{}.vaulted-backup",
            chrono_like_timestamp()
        ));

        let mut output = File::create(&output_path).map_err(|err| err.to_string())?;
        output
            .write_all(&encrypted)
            .map_err(|err| err.to_string())?;

        Ok(output_path.display().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn restore_wallet_from_encrypted_backup(
    pin: ZeroizingPassword,
    wallet_name: Option<String>,
    passphrase: Option<String>,
    pending: tauri::State<'_, PendingBackupImport>,
) -> Result<WalletInfo, String> {
    let path = pending
        .path
        .lock()
        .map_err(|_| "pending import lock poisoned".to_owned())?
        .clone()
        .ok_or_else(|| "no backup file selected".to_owned())?;

    let wallet_name = wallet_name.unwrap_or_else(|| "Main Wallet".to_owned());
    let passphrase = Zeroizing::new(passphrase.unwrap_or_default());
    let result = tauri::async_runtime::spawn_blocking(move || {
        let encrypted = std::fs::read(&path).map_err(|err| err.to_string())?;
        let pin = pin.into_inner();
        let (phrase, stored_name) =
            decrypt_backup_blob(&encrypted, Zeroizing::new(pin.as_str().to_owned()))?;
        let restore_name = if wallet_name.trim().is_empty() {
            stored_name.unwrap_or_else(|| "Main Wallet".to_owned())
        } else {
            wallet_name
        };
        vaulted_core::vaulted_restore_wallet_named_with_passphrase(
            Zeroizing::new(phrase),
            pin,
            &restore_name,
            passphrase.as_str(),
        )
        .map(map_wallet_info)
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?;

    if let Ok(mut guard) = pending.path.lock() {
        *guard = None;
    }

    result
}

#[tauri::command]
pub(crate) async fn open_file_dialog(
    app_handle: tauri::AppHandle,
    pending: tauri::State<'_, PendingBackupImport>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;

    let file = app_handle
        .dialog()
        .file()
        .add_filter("Vaulted Backup", &["vaulted-backup", "enc"])
        .blocking_pick_file();

    let Some(file) = file else {
        if let Ok(mut guard) = pending.path.lock() {
            *guard = None;
        }
        return Ok(None);
    };

    let path = PathBuf::from(file.to_string());
    let display_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());

    if let Ok(mut guard) = pending.path.lock() {
        *guard = Some(path);
    }

    Ok(Some(display_name))
}

pub(crate) fn encrypt_backup_blob(
    phrase: &Zeroizing<String>,
    wallet_name: &str,
    pin: &Zeroizing<String>,
) -> Result<Vec<u8>, String> {
    let mut salt = [0u8; BACKUP_SALT_LEN];
    let mut nonce_bytes = [0u8; BACKUP_NONCE_LEN];
    rand::TryRngCore::try_fill_bytes(&mut rand::rngs::OsRng, &mut salt)
        .expect("OS RNG should not fail");
    rand::TryRngCore::try_fill_bytes(&mut rand::rngs::OsRng, &mut nonce_bytes)
        .expect("OS RNG should not fail");
    encrypt_backup_blob_with_materials(phrase, wallet_name, pin, salt, nonce_bytes)
}

pub(crate) fn encrypt_backup_blob_with_materials(
    phrase: &Zeroizing<String>,
    wallet_name: &str,
    pin: &Zeroizing<String>,
    salt: [u8; BACKUP_SALT_LEN],
    nonce_bytes: [u8; BACKUP_NONCE_LEN],
) -> Result<Vec<u8>, String> {
    let mut zip_buffer = std::io::Cursor::new(Vec::new());
    {
        let mut archive = zip::ZipWriter::new(&mut zip_buffer);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        archive
            .start_file("recovery-phrase.txt", options)
            .map_err(|err| err.to_string())?;
        archive
            .write_all(phrase.as_bytes())
            .map_err(|err| err.to_string())?;
        archive
            .start_file("wallet-name.txt", options)
            .map_err(|err| err.to_string())?;
        archive
            .write_all(wallet_name.as_bytes())
            .map_err(|err| err.to_string())?;
        archive.finish().map_err(|err| err.to_string())?;
    }

    let zip_bytes = zip_buffer.into_inner();
    let argon2 = Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(BACKUP_M_COST_KIB, BACKUP_T_COST, BACKUP_P_COST, Some(32))
            .map_err(|err| err.to_string())?,
    );

    let mut key = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(pin.as_bytes(), &salt, &mut *key)
        .map_err(|err| err.to_string())?;

    let cipher = Aes256Gcm::new_from_slice(&*key).map_err(|err| err.to_string())?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), zip_bytes.as_ref())
        .map_err(|err| err.to_string())?;

    let mut output = Vec::with_capacity(68 + ciphertext.len());
    output.extend_from_slice(BACKUP_MAGIC_V2);
    output.extend_from_slice(&BACKUP_M_COST_KIB.to_le_bytes());
    output.extend_from_slice(&BACKUP_T_COST.to_le_bytes());
    output.extend_from_slice(&BACKUP_P_COST.to_le_bytes());
    output.extend_from_slice(&salt);
    output.extend_from_slice(&nonce_bytes);
    output.extend_from_slice(&(ciphertext.len() as u32).to_le_bytes());
    output.extend_from_slice(&ciphertext);
    Ok(output)
}

pub(crate) fn decrypt_backup_blob(
    encrypted: &[u8],
    pin: Zeroizing<String>,
) -> Result<(String, Option<String>), String> {
    if encrypted.len() < 5 + BACKUP_SALT_LEN + BACKUP_NONCE_LEN + 4 {
        return Err("invalid backup file".to_string());
    }

    let (m_cost, t_cost, p_cost, salt, nonce_bytes, ciphertext) = if encrypted.len()
        >= 8 + 4 + 4 + 4 + BACKUP_SALT_LEN + BACKUP_NONCE_LEN + 4
        && &encrypted[..8] == BACKUP_MAGIC_V2
    {
        let m_cost = u32::from_le_bytes(
            encrypted[8..12]
                .try_into()
                .map_err(|_| "invalid backup m_cost".to_string())?,
        );
        let t_cost = u32::from_le_bytes(
            encrypted[12..16]
                .try_into()
                .map_err(|_| "invalid backup t_cost".to_string())?,
        );
        let p_cost = u32::from_le_bytes(
            encrypted[16..20]
                .try_into()
                .map_err(|_| "invalid backup p_cost".to_string())?,
        );
        let salt = &encrypted[20..52];
        let nonce_bytes = &encrypted[52..64];
        let ciphertext_len = u32::from_le_bytes(
            encrypted[64..68]
                .try_into()
                .map_err(|_| "invalid backup length".to_string())?,
        ) as usize;
        if encrypted.len() < 68 + ciphertext_len {
            return Err("truncated backup file".to_string());
        }
        (
            m_cost,
            t_cost,
            p_cost,
            salt,
            nonce_bytes,
            &encrypted[68..68 + ciphertext_len],
        )
    } else if &encrypted[..5] == b"VLTD1" {
        let ciphertext_len = u32::from_le_bytes(
            encrypted[49..53]
                .try_into()
                .map_err(|_| "invalid backup length".to_string())?,
        ) as usize;
        if encrypted.len() < 53 + ciphertext_len {
            return Err("truncated backup file".to_string());
        }
        (
            BACKUP_M_COST_KIB,
            BACKUP_T_COST,
            BACKUP_P_COST,
            &encrypted[5..37],
            &encrypted[37..49],
            &encrypted[53..53 + ciphertext_len],
        )
    } else {
        return Err("invalid backup header".to_string());
    };

    validate_backup_kdf_params(m_cost, t_cost, p_cost)?;
    let argon2 = Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(m_cost, t_cost, p_cost, Some(32)).map_err(|err| err.to_string())?,
    );

    let mut key = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(pin.as_bytes(), salt, &mut *key)
        .map_err(|err| err.to_string())?;

    let cipher = Aes256Gcm::new_from_slice(&*key).map_err(|err| err.to_string())?;
    let decrypted = cipher
        .decrypt(Nonce::from_slice(nonce_bytes), ciphertext.as_ref())
        .map_err(|_| "invalid pin or corrupted backup".to_string())?;

    let cursor = std::io::Cursor::new(decrypted);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|err| err.to_string())?;
    let mut phrase = String::new();
    archive
        .by_name("recovery-phrase.txt")
        .map_err(|err| err.to_string())?
        .read_to_string(&mut phrase)
        .map_err(|err| err.to_string())?;
    let wallet_name = archive
        .by_name("wallet-name.txt")
        .ok()
        .and_then(|mut file| {
            let mut name = String::new();
            file.read_to_string(&mut name).ok()?;
            Some(name.trim().to_owned())
        })
        .filter(|value| !value.is_empty());

    Ok((phrase.trim().to_owned(), wallet_name))
}

fn validate_backup_kdf_params(m_cost: u32, t_cost: u32, p_cost: u32) -> Result<(), String> {
    if !(8 * 1024..=MAX_BACKUP_M_COST_KIB).contains(&m_cost) {
        return Err("backup memory cost is outside supported bounds".to_owned());
    }
    if t_cost == 0 || t_cost > MAX_BACKUP_T_COST {
        return Err("backup time cost is outside supported bounds".to_owned());
    }
    if p_cost == 0 || p_cost > MAX_BACKUP_P_COST {
        return Err("backup parallelism cost is outside supported bounds".to_owned());
    }
    Ok(())
}
