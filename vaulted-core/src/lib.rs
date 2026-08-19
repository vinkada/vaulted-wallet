pub mod crypto;
pub mod storage;

use thiserror::Error;
use zeroize::Zeroizing;

use crate::{
    crypto::{
        BitcoinAddressType, BitcoinSigningRequest, BitcoinUtxo, CryptoError,
        EthereumEip1559SigningRequest, MasterKey, OwnedBitcoinSigningUtxo,
        SplTransferSigningRequest, WordCount, derive_bitcoin_address_from_xpub, derive_master_key,
        ethereum_mainnet_transfer_request, ethereum_mainnet_transfer_request_eip1559,
        generate_mnemonic, mnemonic_to_seed, validate_eth_address as crypto_validate_eth_address,
        validate_mnemonic,
    },
    storage::{
        StorageError, WalletEntry, active_wallet_entry, active_wallet_name, increment_change_index,
        load_master_seed_named, load_wallet_manifest, set_active_wallet, store_master_seed_named,
        upsert_wallet_manifest_entry_full, upsert_wallet_manifest_entry_with_passphrase,
        upsert_watch_only_wallet_entry, wallet_name_exists,
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalletInfo {
    pub btc_address: String,
    pub eth_address: String,
    pub sol_address: String,
    pub ltc_address: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct WalletCreated {
    pub btc_address: String,
    pub eth_address: String,
    pub sol_address: String,
    pub ltc_address: String,
    pub mnemonic: Zeroizing<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UtxoInput {
    pub txid: String,
    pub vout: u32,
    pub value_sat: u64,
    pub script_pubkey_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EthTxInput {
    pub nonce: u64,
    pub gas_limit: u64,
    pub max_priority_fee_per_gas: u128,
    pub max_fee_per_gas: u128,
    pub recipient: String,
    pub value_wei: u128,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtcUtxo {
    pub txid: String,
    pub vout: u32,
    pub value: u64,
    pub address: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplTransferInput {
    pub mint_address: String,
    pub recipient_owner_address: String,
    pub amount: u64,
    pub recent_blockhash: String,
    pub create_recipient_associated_token_account: bool,
    pub compute_unit_price_microlamports: u64,
    pub compute_unit_limit: u32,
}

#[derive(Debug, Error)]
pub enum VaultedError {
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error("slip39 error: {0}")]
    Slip39(String),
    #[error("Watch-only wallet cannot sign transactions")]
    WatchOnlyCannotSign,
}

pub fn vaulted_create_wallet(password: Zeroizing<String>) -> Result<WalletCreated, VaultedError> {
    vaulted_create_wallet_named(password, "Main Wallet")
}

pub fn vaulted_create_wallet_named(
    password: Zeroizing<String>,
    wallet_name: &str,
) -> Result<WalletCreated, VaultedError> {
    vaulted_create_wallet_named_with_passphrase(password, wallet_name, "")
}

pub fn vaulted_create_wallet_named_with_passphrase(
    password: Zeroizing<String>,
    wallet_name: &str,
    passphrase: &str,
) -> Result<WalletCreated, VaultedError> {
    vaulted_create_wallet_named_with_options(password, wallet_name, passphrase, "legacy")
}

pub fn vaulted_create_wallet_named_with_options(
    password: Zeroizing<String>,
    wallet_name: &str,
    passphrase: &str,
    address_type: &str,
) -> Result<WalletCreated, VaultedError> {
    if wallet_name_exists(wallet_name, &password)? {
        return Err(StorageError::WalletAlreadyExists.into());
    }
    let mnemonic = generate_mnemonic(WordCount::TwentyFour)?;
    let seed = mnemonic_to_seed(mnemonic.as_str(), passphrase)?;
    let mut wallet_info = wallet_info_from_seed(&seed[..])?;
    let master = master_key_from_seed(&seed[..])?;
    match address_type {
        "segwit" => wallet_info.btc_address = master.derive_bitcoin_segwit_address()?,
        "taproot" => wallet_info.btc_address = master.derive_bitcoin_taproot_address()?,
        _ => {}
    }
    let manifest_password = clone_zeroizing_string(&password);
    store_master_seed_named(Zeroizing::new(seed.to_vec()), password, wallet_name)?;
    upsert_wallet_manifest_entry_full(
        wallet_name,
        &wallet_info.btc_address,
        &wallet_info.eth_address,
        &wallet_info.sol_address,
        &wallet_info.ltc_address,
        !passphrase.is_empty(),
        address_type,
        manifest_password,
    )?;

    Ok(WalletCreated {
        btc_address: wallet_info.btc_address,
        eth_address: wallet_info.eth_address,
        sol_address: wallet_info.sol_address,
        ltc_address: wallet_info.ltc_address,
        mnemonic,
    })
}

pub fn vaulted_restore_wallet(
    mnemonic: Zeroizing<String>,
    password: Zeroizing<String>,
) -> Result<WalletInfo, VaultedError> {
    vaulted_restore_wallet_named(mnemonic, password, "Main Wallet")
}

pub fn vaulted_restore_wallet_named(
    mnemonic: Zeroizing<String>,
    password: Zeroizing<String>,
    wallet_name: &str,
) -> Result<WalletInfo, VaultedError> {
    if !validate_mnemonic(mnemonic.as_str()) {
        return Err(CryptoError::InvalidMnemonic.into());
    }

    create_or_restore_wallet(mnemonic, password, wallet_name, "")
}

pub fn vaulted_restore_wallet_named_with_passphrase(
    mnemonic: Zeroizing<String>,
    password: Zeroizing<String>,
    wallet_name: &str,
    passphrase: &str,
) -> Result<WalletInfo, VaultedError> {
    if !validate_mnemonic(mnemonic.as_str()) {
        return Err(CryptoError::InvalidMnemonic.into());
    }

    create_or_restore_wallet(mnemonic, password, wallet_name, passphrase)
}

pub fn vaulted_get_addresses(password: Zeroizing<String>) -> Result<WalletInfo, VaultedError> {
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    wallet_info_from_seed(&seed[..])
}

pub fn vaulted_tracked_btc_addresses(
    password: Zeroizing<String>,
) -> Result<Vec<String>, VaultedError> {
    let entry = active_wallet_entry(clone_zeroizing_string(&password))?;
    let mut addresses = vec![entry.btc_address.clone()];
    if !entry.watch_only {
        let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
        let seed = load_master_seed_named(password, &active_wallet)?;
        let master = master_key_from_seed(&seed)?;
        let address_type = BitcoinAddressType::from_label(&entry.address_type);
        for index in 0..entry.btc_change_index {
            let address = master.derive_bitcoin_change_address(address_type, index)?;
            if !addresses.contains(&address) {
                addresses.push(address);
            }
        }
    }
    Ok(addresses)
}

pub fn vaulted_tracked_ltc_addresses(
    password: Zeroizing<String>,
) -> Result<Vec<String>, VaultedError> {
    let entry = active_wallet_entry(clone_zeroizing_string(&password))?;
    let mut addresses = vec![entry.ltc_address.clone()];
    if !entry.watch_only {
        let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
        let seed = load_master_seed_named(password, &active_wallet)?;
        let master = master_key_from_seed(&seed)?;
        for index in 0..entry.ltc_change_index {
            let address = master.derive_litecoin_change_address(index)?;
            if !addresses.contains(&address) {
                addresses.push(address);
            }
        }
    }
    Ok(addresses
        .into_iter()
        .filter(|address| !address.is_empty())
        .collect())
}

pub fn vaulted_switch_wallet_with_password(
    wallet_name: &str,
    password: Zeroizing<String>,
) -> Result<WalletInfo, VaultedError> {
    let manifest = set_active_wallet(wallet_name, password)?;
    let wallet = manifest
        .wallets
        .into_iter()
        .find(|entry| entry.name == wallet_name)
        .ok_or(StorageError::WalletNotFound)?;
    Ok(WalletInfo {
        btc_address: wallet.btc_address,
        eth_address: wallet.eth_address,
        sol_address: wallet.sol_address,
        ltc_address: wallet.ltc_address,
    })
}

pub fn vaulted_get_all_wallets_with_password(
    password: Zeroizing<String>,
) -> Result<Vec<WalletEntry>, VaultedError> {
    let manifest = load_wallet_manifest(password)?;
    let mut wallets = manifest.wallets;
    if let Some(index) = wallets
        .iter()
        .position(|entry| entry.name == manifest.active)
    {
        let active = wallets.remove(index);
        wallets.insert(0, active);
    }
    Ok(wallets)
}

pub fn vaulted_import_watch_only_wallet(
    xpub: String,
    label: String,
    password: Zeroizing<String>,
) -> Result<WalletInfo, VaultedError> {
    let (btc_address, address_type) = derive_bitcoin_address_from_xpub(&xpub)?;
    upsert_watch_only_wallet_entry(
        &label,
        &xpub,
        &btc_address,
        match address_type {
            BitcoinAddressType::Legacy => "legacy",
            BitcoinAddressType::Segwit => "segwit",
            BitcoinAddressType::Taproot => "taproot",
        },
        password,
    )?;
    Ok(WalletInfo {
        btc_address,
        eth_address: String::new(),
        sol_address: String::new(),
        ltc_address: String::new(),
    })
}

fn ensure_active_wallet_can_sign(password: Zeroizing<String>) -> Result<(), VaultedError> {
    let entry = active_wallet_entry(password)?;
    if entry.watch_only {
        Err(VaultedError::WatchOnlyCannotSign)
    } else {
        Ok(())
    }
}

fn clone_private_key(key: &Zeroizing<[u8; 32]>) -> Zeroizing<[u8; 32]> {
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&key[..]);
    Zeroizing::new(bytes)
}

fn bitcoin_receive_address_for_type(
    master: &MasterKey,
    address_type: BitcoinAddressType,
) -> Result<String, VaultedError> {
    Ok(match address_type {
        BitcoinAddressType::Legacy => master.derive_bitcoin_address()?,
        BitcoinAddressType::Segwit => master.derive_bitcoin_segwit_address()?,
        BitcoinAddressType::Taproot => master.derive_bitcoin_taproot_address()?,
    })
}

fn bitcoin_receive_private_key_for_type(
    master: &MasterKey,
    address_type: BitcoinAddressType,
) -> Result<Zeroizing<[u8; 32]>, VaultedError> {
    Ok(match address_type {
        BitcoinAddressType::Legacy => master.derive_bitcoin_private_key()?,
        BitcoinAddressType::Segwit => master.derive_bitcoin_segwit_private_key()?,
        BitcoinAddressType::Taproot => master.derive_bitcoin_taproot_private_key()?,
    })
}

fn bitcoin_owned_signing_utxos(
    master: &MasterKey,
    utxos: Vec<BtcUtxo>,
    address_type: BitcoinAddressType,
    receive_address: &str,
    receive_private_key: &Zeroizing<[u8; 32]>,
    known_change_count: u32,
) -> Result<Vec<OwnedBitcoinSigningUtxo>, VaultedError> {
    let mut change_keys = Vec::new();
    for index in 0..known_change_count {
        change_keys.push((
            master.derive_bitcoin_change_address(address_type, index)?,
            master.derive_bitcoin_change_private_key(address_type, index)?,
        ));
    }

    let owned = utxos
        .into_iter()
        .map(|utxo| {
            let owner_address = utxo.address.unwrap_or_else(|| receive_address.to_owned());
            let owner_private_key = if owner_address == receive_address {
                clone_private_key(receive_private_key)
            } else {
                change_keys
                    .iter()
                    .find(|(address, _)| address == &owner_address)
                    .map(|(_, private_key)| clone_private_key(private_key))
                    .ok_or_else(|| CryptoError::InvalidBitcoinAddress(owner_address.clone()))?
            };
            Ok(OwnedBitcoinSigningUtxo {
                txid: utxo.txid,
                vout: utxo.vout,
                value_sat: utxo.value,
                owner_address,
                owner_private_key,
            })
        })
        .collect::<Result<Vec<_>, CryptoError>>()?;
    Ok(owned)
}

fn litecoin_owned_signing_utxos(
    master: &MasterKey,
    utxos: Vec<BtcUtxo>,
    receive_address: &str,
    receive_private_key: &Zeroizing<[u8; 32]>,
    known_change_count: u32,
) -> Result<Vec<OwnedBitcoinSigningUtxo>, VaultedError> {
    let mut change_keys = Vec::new();
    for index in 0..known_change_count {
        change_keys.push((
            master.derive_litecoin_change_address(index)?,
            master.derive_litecoin_change_private_key(index)?,
        ));
    }

    let owned = utxos
        .into_iter()
        .map(|utxo| {
            let owner_address = utxo.address.unwrap_or_else(|| receive_address.to_owned());
            let owner_private_key = if owner_address == receive_address {
                clone_private_key(receive_private_key)
            } else {
                change_keys
                    .iter()
                    .find(|(address, _)| address == &owner_address)
                    .map(|(_, private_key)| clone_private_key(private_key))
                    .ok_or_else(|| CryptoError::InvalidBitcoinAddress(owner_address.clone()))?
            };
            Ok(OwnedBitcoinSigningUtxo {
                txid: utxo.txid,
                vout: utxo.vout,
                value_sat: utxo.value,
                owner_address,
                owner_private_key,
            })
        })
        .collect::<Result<Vec<_>, CryptoError>>()?;
    Ok(owned)
}

pub fn vaulted_sign_bitcoin(
    password: Zeroizing<String>,
    utxo: UtxoInput,
    recipient: String,
    amount_sat: u64,
) -> Result<String, VaultedError> {
    ensure_active_wallet_can_sign(clone_zeroizing_string(&password))?;
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    let master = master_key_from_seed(&seed)?;
    let request = BitcoinSigningRequest {
        utxo: BitcoinUtxo {
            txid: utxo.txid,
            vout: utxo.vout,
            value_sat: utxo.value_sat,
            script_pubkey_hex: utxo.script_pubkey_hex,
        },
        recipient_address: recipient,
        amount_sat,
    };

    Ok(master.sign_derived_bitcoin_psbt(&request)?)
}

pub fn vaulted_build_and_sign_btc_tx(
    password: Zeroizing<String>,
    utxos: Vec<BtcUtxo>,
    recipient: String,
    amount_sat: u64,
    fee_sat: u64,
) -> Result<String, VaultedError> {
    vaulted_build_and_sign_btc_tx_with_fixed_fee(password, utxos, recipient, amount_sat, fee_sat)
}

pub fn vaulted_build_and_sign_btc_tx_with_fixed_fee(
    password: Zeroizing<String>,
    utxos: Vec<BtcUtxo>,
    recipient: String,
    amount_sat: u64,
    fee_sat: u64,
) -> Result<String, VaultedError> {
    ensure_active_wallet_can_sign(clone_zeroizing_string(&password))?;
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let entry = active_wallet_entry(clone_zeroizing_string(&password))?;
    let change_index =
        increment_change_index(&active_wallet, "BTC", clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    let master = master_key_from_seed(&seed)?;
    let address_type = BitcoinAddressType::from_label(&entry.address_type);
    let receive = bitcoin_receive_address_for_type(&master, address_type)?;
    let receive_private_key = bitcoin_receive_private_key_for_type(&master, address_type)?;
    let owned_utxos = bitcoin_owned_signing_utxos(
        &master,
        utxos,
        address_type,
        &receive,
        &receive_private_key,
        entry.btc_change_index,
    )?;
    let change = master.derive_bitcoin_change_address(address_type, change_index)?;
    Ok(crypto::build_and_sign_btc_tx_with_owned_inputs(
        Some(&change),
        &owned_utxos,
        &recipient,
        amount_sat,
        fee_sat,
    )?)
}

pub fn vaulted_build_and_sign_btc_tx_with_fee_rate(
    password: Zeroizing<String>,
    utxos: Vec<BtcUtxo>,
    recipient: String,
    amount_sat: u64,
    fee_rate_sat_per_vb: u64,
) -> Result<String, VaultedError> {
    ensure_active_wallet_can_sign(clone_zeroizing_string(&password))?;
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let entry = active_wallet_entry(clone_zeroizing_string(&password))?;
    let change_index =
        increment_change_index(&active_wallet, "BTC", clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    let master = master_key_from_seed(&seed)?;
    let address_type = BitcoinAddressType::from_label(&entry.address_type);
    let receive = bitcoin_receive_address_for_type(&master, address_type)?;
    let receive_private_key = bitcoin_receive_private_key_for_type(&master, address_type)?;
    let owned_utxos = bitcoin_owned_signing_utxos(
        &master,
        utxos,
        address_type,
        &receive,
        &receive_private_key,
        entry.btc_change_index,
    )?;
    let change = master.derive_bitcoin_change_address(address_type, change_index)?;
    Ok(crypto::build_and_sign_btc_tx_with_owned_inputs_fee_rate(
        Some(&change),
        &owned_utxos,
        &recipient,
        amount_sat,
        fee_rate_sat_per_vb,
    )?)
}

pub fn vaulted_sign_ethereum(
    password: Zeroizing<String>,
    tx: EthTxInput,
    chain_id: u64,
) -> Result<String, VaultedError> {
    ensure_active_wallet_can_sign(clone_zeroizing_string(&password))?;
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    let master = master_key_from_seed(&seed)?;
    let request = EthereumEip1559SigningRequest {
        chain_id,
        nonce: tx.nonce,
        gas_limit: tx.gas_limit,
        max_priority_fee_per_gas: tx.max_priority_fee_per_gas,
        max_fee_per_gas: tx.max_fee_per_gas,
        recipient_address: tx.recipient,
        value_wei: tx.value_wei,
        data: vec![],
    };

    Ok(master.sign_derived_ethereum_eip1559(&request)?)
}

pub fn vaulted_sign_ethereum_transfer(
    password: Zeroizing<String>,
    recipient: String,
    amount_wei: u128,
    nonce: u64,
    gas_price_wei: u128,
    chain_id: u64,
) -> Result<String, VaultedError> {
    ensure_active_wallet_can_sign(clone_zeroizing_string(&password))?;
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    let master = master_key_from_seed(&seed)?;
    let request =
        ethereum_mainnet_transfer_request(chain_id, nonce, gas_price_wei, recipient, amount_wei);
    Ok(master.sign_derived_ethereum_eip1559(&request)?)
}

pub fn vaulted_sign_ethereum_transfer_eip1559(
    password: Zeroizing<String>,
    recipient: String,
    amount_wei: u128,
    nonce: u64,
    max_priority_fee_per_gas: u128,
    max_fee_per_gas: u128,
    chain_id: u64,
) -> Result<String, VaultedError> {
    ensure_active_wallet_can_sign(clone_zeroizing_string(&password))?;
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    let master = master_key_from_seed(&seed)?;
    let request = ethereum_mainnet_transfer_request_eip1559(
        chain_id,
        nonce,
        max_priority_fee_per_gas,
        max_fee_per_gas,
        recipient,
        amount_wei,
    );
    Ok(master.sign_derived_ethereum_eip1559(&request)?)
}

pub fn vaulted_sign_erc20_transfer(
    password: Zeroizing<String>,
    token_contract: &str,
    recipient: String,
    amount_smallest_unit: u128,
    nonce: u64,
    gas_price_wei: u128,
    chain_id: u64,
) -> Result<String, VaultedError> {
    ensure_active_wallet_can_sign(clone_zeroizing_string(&password))?;
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    let master = master_key_from_seed(&seed)?;
    Ok(master.sign_derived_erc20_transfer(
        token_contract,
        &recipient,
        amount_smallest_unit,
        nonce,
        gas_price_wei,
        chain_id,
    )?)
}

#[allow(clippy::too_many_arguments)]
pub fn vaulted_sign_erc20_transfer_eip1559(
    password: Zeroizing<String>,
    token_contract: &str,
    recipient: String,
    amount_smallest_unit: u128,
    nonce: u64,
    max_priority_fee_per_gas: u128,
    max_fee_per_gas: u128,
    chain_id: u64,
) -> Result<String, VaultedError> {
    ensure_active_wallet_can_sign(clone_zeroizing_string(&password))?;
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    let master = master_key_from_seed(&seed)?;
    Ok(master.sign_derived_erc20_transfer_eip1559(
        token_contract,
        &recipient,
        amount_smallest_unit,
        nonce,
        max_priority_fee_per_gas,
        max_fee_per_gas,
        chain_id,
    )?)
}

pub fn vaulted_build_and_sign_ltc_tx(
    password: Zeroizing<String>,
    utxos: Vec<BtcUtxo>,
    recipient: String,
    amount_sat: u64,
    fee_sat: u64,
) -> Result<String, VaultedError> {
    ensure_active_wallet_can_sign(clone_zeroizing_string(&password))?;
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let entry = active_wallet_entry(clone_zeroizing_string(&password))?;
    let change_index =
        increment_change_index(&active_wallet, "LTC", clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    let master = master_key_from_seed(&seed)?;
    let receive = master.derive_litecoin_address()?;
    let receive_private_key = master.derive_litecoin_private_key()?;
    let owned_utxos = litecoin_owned_signing_utxos(
        &master,
        utxos,
        &receive,
        &receive_private_key,
        entry.ltc_change_index,
    )?;
    let change = master.derive_litecoin_change_address(change_index)?;
    Ok(crypto::build_and_sign_ltc_tx_with_owned_inputs(
        Some(&change),
        &owned_utxos,
        &recipient,
        amount_sat,
        fee_sat,
    )?)
}

pub fn vaulted_sign_solana_transfer(
    password: Zeroizing<String>,
    recipient: String,
    lamports: u64,
    recent_blockhash: String,
) -> Result<String, VaultedError> {
    ensure_active_wallet_can_sign(clone_zeroizing_string(&password))?;
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    let master = master_key_from_seed(&seed)?;
    Ok(master.sign_derived_solana_transfer(&recipient, lamports, &recent_blockhash)?)
}

pub fn vaulted_sign_solana_transfer_with_priority_fee(
    password: Zeroizing<String>,
    recipient: String,
    lamports: u64,
    recent_blockhash: String,
    compute_unit_price_microlamports: u64,
    compute_unit_limit: u32,
) -> Result<String, VaultedError> {
    ensure_active_wallet_can_sign(clone_zeroizing_string(&password))?;
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    let master = master_key_from_seed(&seed)?;
    Ok(master.sign_derived_solana_transfer_with_priority_fee(
        &recipient,
        lamports,
        &recent_blockhash,
        compute_unit_price_microlamports,
        compute_unit_limit,
    )?)
}

pub fn vaulted_derive_associated_token_account(
    wallet_pubkey: &str,
    mint_pubkey: &str,
) -> Result<String, VaultedError> {
    let wallet = wallet_pubkey
        .parse::<solana_program::pubkey::Pubkey>()
        .map_err(|_| CryptoError::InvalidDerivationPath("invalid solana wallet".to_owned()))?;
    let mint = mint_pubkey
        .parse::<solana_program::pubkey::Pubkey>()
        .map_err(|_| CryptoError::InvalidDerivationPath("invalid spl mint".to_owned()))?;
    Ok(crypto::derive_associated_token_account(&wallet, &mint).to_string())
}

pub fn vaulted_sign_spl_token_transfer(
    password: Zeroizing<String>,
    input: SplTransferInput,
) -> Result<String, VaultedError> {
    ensure_active_wallet_can_sign(clone_zeroizing_string(&password))?;
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    let master = master_key_from_seed(&seed)?;
    Ok(
        master.sign_derived_spl_token_transfer(&SplTransferSigningRequest {
            mint_address: input.mint_address,
            recipient_owner_address: input.recipient_owner_address,
            amount: input.amount,
            recent_blockhash: input.recent_blockhash,
            create_recipient_associated_token_account: input
                .create_recipient_associated_token_account,
            compute_unit_price_microlamports: input.compute_unit_price_microlamports,
            compute_unit_limit: input.compute_unit_limit,
        })?,
    )
}

pub fn vaulted_validate_eth_address(address: &str) -> Result<(), VaultedError> {
    Ok(crypto_validate_eth_address(address)?)
}

pub fn vaulted_generate_slip39_shares(
    password: Zeroizing<String>,
    threshold: u8,
    total_shares: u8,
) -> Result<Vec<String>, VaultedError> {
    let active_wallet = active_wallet_name(clone_zeroizing_string(&password))?;
    let seed = load_master_seed_named(password, &active_wallet)?;
    generate_slip39_shares_from_secret(&seed, threshold, total_shares, "")
}

pub fn generate_slip39_shares_from_secret(
    master_secret: &[u8],
    threshold: u8,
    total_shares: u8,
    passphrase: &str,
) -> Result<Vec<String>, VaultedError> {
    if threshold == 0 || total_shares == 0 || threshold > total_shares || total_shares > 16 {
        return Err(VaultedError::Slip39(
            "invalid Shamir threshold/total shares".to_owned(),
        ));
    }

    let group_shares = sssmc39::generate_mnemonics(
        1,
        &[(threshold, total_shares)],
        master_secret,
        passphrase,
        0,
    )
    .map_err(|err| VaultedError::Slip39(err.to_string()))?;
    group_shares
        .into_iter()
        .flat_map(|group| group.member_shares.into_iter())
        .map(|share| {
            share
                .to_mnemonic()
                .map(|words| words.join(" "))
                .map_err(|err| VaultedError::Slip39(err.to_string()))
        })
        .collect()
}

pub fn vaulted_combine_slip39_shares(
    shares: &[String],
    passphrase: &str,
) -> Result<Zeroizing<Vec<u8>>, VaultedError> {
    combine_slip39_mnemonic_shares(shares, passphrase).map(Zeroizing::new)
}

pub fn combine_slip39_mnemonic_shares(
    shares: &[String],
    passphrase: &str,
) -> Result<Vec<u8>, VaultedError> {
    if shares.is_empty() {
        return Err(VaultedError::Slip39("no Shamir shares provided".to_owned()));
    }
    let mnemonics = shares
        .iter()
        .map(|share| {
            share
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    sssmc39::combine_mnemonics(&mnemonics, passphrase)
        .map_err(|err| VaultedError::Slip39(err.to_string()))
}

pub fn vaulted_restore_wallet_from_seed(
    seed: Zeroizing<Vec<u8>>,
    password: Zeroizing<String>,
    wallet_name: &str,
    passphrase_protected: bool,
) -> Result<WalletInfo, VaultedError> {
    if wallet_name_exists(wallet_name, &password)? {
        return Err(StorageError::WalletAlreadyExists.into());
    }
    let wallet_info = wallet_info_from_seed(&seed)?;
    let manifest_password = clone_zeroizing_string(&password);
    store_master_seed_named(seed, password, wallet_name)?;
    upsert_wallet_manifest_entry_with_passphrase(
        wallet_name,
        &wallet_info.btc_address,
        &wallet_info.eth_address,
        &wallet_info.sol_address,
        &wallet_info.ltc_address,
        passphrase_protected,
        manifest_password,
    )?;
    Ok(wallet_info)
}

fn create_or_restore_wallet(
    mnemonic: Zeroizing<String>,
    password: Zeroizing<String>,
    wallet_name: &str,
    passphrase: &str,
) -> Result<WalletInfo, VaultedError> {
    if wallet_name_exists(wallet_name, &password)? {
        return Err(StorageError::WalletAlreadyExists.into());
    }
    let seed = mnemonic_to_seed(mnemonic.as_str(), passphrase)?;
    let wallet_info = wallet_info_from_seed(&seed[..])?;
    let manifest_password = clone_zeroizing_string(&password);
    store_master_seed_named(Zeroizing::new(seed.to_vec()), password, wallet_name)?;
    upsert_wallet_manifest_entry_with_passphrase(
        wallet_name,
        &wallet_info.btc_address,
        &wallet_info.eth_address,
        &wallet_info.sol_address,
        &wallet_info.ltc_address,
        !passphrase.is_empty(),
        manifest_password,
    )?;
    Ok(wallet_info)
}

fn wallet_info_from_seed(seed: &[u8]) -> Result<WalletInfo, VaultedError> {
    let master = master_key_from_seed(seed)?;
    Ok(WalletInfo {
        btc_address: master.derive_bitcoin_address()?,
        eth_address: master.derive_ethereum_address()?,
        sol_address: master.derive_solana_address()?,
        ltc_address: master.derive_litecoin_address()?,
    })
}

fn master_key_from_seed(seed: &[u8]) -> Result<MasterKey, VaultedError> {
    let mut seed_buf = Zeroizing::new([0u8; 64]);
    if seed.len() != seed_buf.len() {
        return Err(CryptoError::InvalidMnemonic.into());
    }

    seed_buf.copy_from_slice(seed);
    Ok(derive_master_key(&seed_buf)?)
}

fn clone_zeroizing_string(value: &Zeroizing<String>) -> Zeroizing<String> {
    Zeroizing::new(value.as_str().to_owned())
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    use bitcoin::hashes::{Hash, hash160};
    use bitcoin::{
        Transaction as BitcoinTransaction, consensus::encode::deserialize, key::Secp256k1,
        opcodes::all, script::Builder,
    };
    use secp256k1::{PublicKey as Secp256k1PublicKey, SecretKey};

    use super::*;

    const TEST_DATA_DIR_ENV: &str = "VAULTED_DATA_DIR";

    fn test_data_dir(name: &str) -> std::path::PathBuf {
        let unique = format!(
            "{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        std::env::temp_dir().join("vaulted-lib-tests").join(unique)
    }

    fn with_test_appdata<T>(name: &str, test: impl FnOnce() -> T) -> T {
        let _guard = crate::storage::test_env_lock()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let path = test_data_dir(name);
        fs::create_dir_all(&path).unwrap();
        let previous_data_dir = std::env::var_os(TEST_DATA_DIR_ENV);
        let previous_appdata = std::env::var_os("APPDATA");
        unsafe { std::env::set_var(TEST_DATA_DIR_ENV, &path) };
        unsafe { std::env::set_var("APPDATA", &path) };

        let result = test();

        match previous_data_dir {
            Some(value) => unsafe { std::env::set_var(TEST_DATA_DIR_ENV, value) },
            None => unsafe { std::env::remove_var(TEST_DATA_DIR_ENV) },
        }
        match previous_appdata {
            Some(value) => unsafe { std::env::set_var("APPDATA", value) },
            None => unsafe { std::env::remove_var("APPDATA") },
        }
        let _ = fs::remove_dir_all(path);
        result
    }

    fn p2pkh_payload_from_address(address: &str) -> Vec<u8> {
        bs58::decode(address).with_check(None).into_vec().unwrap()[1..21].to_vec()
    }

    fn p2pkh_pubkey_hash_from_first_input(raw_tx: &str) -> Vec<u8> {
        let bytes = hex::decode(raw_tx).unwrap();
        let tx: BitcoinTransaction = deserialize(&bytes).unwrap();
        let public_key = tx.input[0]
            .script_sig
            .instructions()
            .filter_map(|instruction| match instruction.unwrap() {
                bitcoin::script::Instruction::PushBytes(bytes) => Some(bytes.as_bytes().to_vec()),
                _ => None,
            })
            .last()
            .unwrap();
        hash160::Hash::hash(&public_key).as_byte_array().to_vec()
    }

    #[test]
    fn vaulted_create_wallet_stores_and_returns_addresses() {
        with_test_appdata("create-wallet", || {
            let created =
                vaulted_create_wallet(Zeroizing::new("create-password".to_owned())).unwrap();

            assert!(created.btc_address.starts_with('1'));
            assert!(created.eth_address.starts_with("0x"));
            assert_eq!(created.mnemonic.split_whitespace().count(), 24);
            assert!(std::env::var_os(TEST_DATA_DIR_ENV).is_some());
        });
    }

    #[test]
    fn vaulted_restore_wallet_stores_seed_and_returns_expected_addresses() {
        with_test_appdata("restore-wallet", || {
            let info = vaulted_restore_wallet(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("restore-password".to_owned()),
            )
            .unwrap();

            assert_eq!(info.btc_address, "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA");
            assert_eq!(
                info.eth_address,
                "0x9858EfFD232B4033E47d90003D41EC34EcaEda94"
            );
        });
    }

    #[test]
    fn vaulted_get_addresses_reads_seed_from_storage() {
        with_test_appdata("get-addresses", || {
            let restored = vaulted_restore_wallet(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("same-password".to_owned()),
            )
            .unwrap();

            let loaded = vaulted_get_addresses(Zeroizing::new("same-password".to_owned())).unwrap();
            assert_eq!(restored, loaded);
        });
    }

    #[test]
    fn backup_restore_roundtrip_survives_fresh_install_directory() {
        let mnemonic = Zeroizing::new(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                .to_owned(),
        );

        let first_install = with_test_appdata("first-install", || {
            vaulted_restore_wallet_named(
                mnemonic.clone(),
                Zeroizing::new("roundtrip-password".to_owned()),
                "Primary",
            )
            .unwrap()
        });

        let second_install = with_test_appdata("second-install", || {
            vaulted_restore_wallet_named(
                mnemonic,
                Zeroizing::new("roundtrip-password".to_owned()),
                "Primary",
            )
            .unwrap()
        });

        assert_eq!(first_install, second_install);
    }

    #[test]
    fn slip39_spec_vector_combines_expected_secret() {
        let shares = vec![
            "shadow pistol academic always adequate wildlife fancy gross oasis cylinder mustang wrist rescue view short owner flip making coding armed"
                .to_owned(),
            "shadow pistol academic acid actress prayer class unknown daughter sweater depict flip twice unkind craft early superior advocate guest smoking"
                .to_owned(),
        ];

        let recovered = combine_slip39_mnemonic_shares(&shares, "TREZOR").unwrap();

        assert_eq!(hex::encode(recovered), "b43ceb7e57a0ea8766221624d01b0864");
    }

    #[test]
    fn slip39_generated_shares_roundtrip_with_crate_combiner() {
        let seed = [0x42u8; 64];
        let shares = generate_slip39_shares_from_secret(&seed, 2, 3, "").unwrap();
        let input = shares
            .iter()
            .take(2)
            .map(|share| {
                share
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();

        let recovered = sssmc39::combine_mnemonics(&input, "").unwrap();

        assert_eq!(recovered, seed);
    }

    #[test]
    fn restore_multiple_wallets_and_switch_active_wallet() {
        with_test_appdata("switch-wallet", || {
            let primary = vaulted_restore_wallet_named(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("wallet-password".to_owned()),
                "Primary Wallet",
            )
            .unwrap();

            let secondary = vaulted_restore_wallet_named(
                Zeroizing::new(
                    "legal winner thank year wave sausage worth useful legal winner thank yellow"
                        .to_owned(),
                ),
                Zeroizing::new("wallet-password".to_owned()),
                "Backup Wallet",
            )
            .unwrap();

            let switched = vaulted_switch_wallet_with_password(
                "Primary Wallet",
                Zeroizing::new("wallet-password".to_owned()),
            )
            .unwrap();
            let wallets =
                vaulted_get_all_wallets_with_password(Zeroizing::new("wallet-password".to_owned()))
                    .unwrap();

            assert_eq!(switched, primary);
            assert_eq!(wallets.len(), 2);
            assert_eq!(wallets[0].name, "Primary Wallet");
            assert_eq!(wallets[1].name, "Backup Wallet");
            assert_ne!(primary, secondary);
        });
    }

    #[test]
    fn corrupted_manifest_fails_closed_until_wallet_is_restored_again() {
        with_test_appdata("corrupt-manifest-lib", || {
            let restored = vaulted_restore_wallet_named(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("seed-password".to_owned()),
                "Primary Wallet",
            )
            .unwrap();

            let manifest_path = std::env::var_os(TEST_DATA_DIR_ENV)
                .map(std::path::PathBuf::from)
                .unwrap()
                .join("vaulted.config.enc");
            fs::write(manifest_path, b"broken manifest").unwrap();

            let error =
                vaulted_get_addresses(Zeroizing::new("seed-password".to_owned())).unwrap_err();
            assert!(matches!(
                error,
                VaultedError::Storage(StorageError::Decrypt)
            ));

            let reloaded = vaulted_restore_wallet_named(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("seed-password".to_owned()),
                "Primary Wallet",
            )
            .unwrap();
            assert_eq!(reloaded, restored);
        });
    }

    #[test]
    fn wrong_password_bubbles_storage_error() {
        with_test_appdata("wrong-password-lib", || {
            vaulted_restore_wallet(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("correct-password".to_owned()),
            )
            .unwrap();

            let error =
                vaulted_get_addresses(Zeroizing::new("wrong-password".to_owned())).unwrap_err();
            assert!(matches!(
                error,
                VaultedError::Storage(StorageError::Decrypt)
            ));
        });
    }

    #[test]
    fn vaulted_sign_bitcoin_returns_expected_raw_tx_hex() {
        with_test_appdata("sign-bitcoin", || {
            vaulted_restore_wallet(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("btc-password".to_owned()),
            )
            .unwrap();

            let seed = mnemonic_to_seed(
                "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
                "TREZOR",
            )
            .unwrap();
            let master = derive_master_key(&seed).unwrap();
            let private_key = master.derive_bitcoin_private_key().unwrap();
            let secret_key = SecretKey::from_slice(&private_key[..]).unwrap();
            let secp = Secp256k1::new();
            let public_key = Secp256k1PublicKey::from_secret_key(&secp, &secret_key);
            let pubkey_hash = hash160::Hash::hash(&public_key.serialize());
            let script_pubkey = Builder::new()
                .push_opcode(all::OP_DUP)
                .push_opcode(all::OP_HASH160)
                .push_slice(pubkey_hash.as_byte_array())
                .push_opcode(all::OP_EQUALVERIFY)
                .push_opcode(all::OP_CHECKSIG)
                .into_script();

            let signed = vaulted_sign_bitcoin(
                Zeroizing::new("btc-password".to_owned()),
                UtxoInput {
                    txid: "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20"
                        .to_owned(),
                    vout: 0,
                    value_sat: 100_000,
                    script_pubkey_hex: hex::encode(script_pubkey.as_bytes()),
                },
                "1BoatSLRHtKNngkdXEeobR76b53LETtpyT".to_owned(),
                90_000,
            )
            .unwrap();

            assert_eq!(
                signed,
                "0200000001201f1e1d1c1b1a191817161514131211100f0e0d0c0b0a090807060504030201000000006a47304402201f380629c860207e8e2bd3066aecb4eff4e5dd73ec1591e63c51d4f5200b3ec102207b2db299704e030c502229fdafdc2e3fd533a1365fc4f08f4906690c4b482847012103aaeb52dd7494c361049de67cc680e83ebcbbbdbeb13637d92cd845f70308af5effffffff01905f0100000000001976a9147680adec8eabcabac676be9e83854ade0bd22cdb88ac00000000"
            );
        });
    }

    #[test]
    fn vaulted_sign_ethereum_returns_expected_raw_tx_hex() {
        with_test_appdata("sign-ethereum", || {
            vaulted_restore_wallet(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("eth-password".to_owned()),
            )
            .unwrap();

            let signed = vaulted_sign_ethereum(
                Zeroizing::new("eth-password".to_owned()),
                EthTxInput {
                    nonce: 7,
                    gas_limit: 21_000,
                    max_priority_fee_per_gas: 1_500_000_000,
                    max_fee_per_gas: 20_000_000_000,
                    recipient: "0x3535353535353535353535353535353535353535".to_owned(),
                    value_wei: 1_000_000_000_000_000u128,
                },
                1,
            )
            .unwrap();

            assert_eq!(
                signed,
                "02f87201078459682f008504a817c80082520894353535353535353535353535353535353535353587038d7ea4c6800080c001a04d9334ee6fe0fa4eee9892d6837669b2733be9fd9108064fd7e8d7031bbdea12a0177c6fb050c05c8df051f4d4c40642b9170f1d6df5960f37c8aabf164fc2d3ce"
            );
        });
    }

    #[test]
    fn vaulted_build_and_sign_btc_tx_returns_expected_raw_tx_hex() {
        with_test_appdata("sign-btc-multi", || {
            vaulted_restore_wallet(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("wrapper-password".to_owned()),
            )
            .unwrap();

            let btc = vaulted_build_and_sign_btc_tx(
                Zeroizing::new("wrapper-password".to_owned()),
                vec![
                    BtcUtxo {
                        txid: "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20"
                            .to_owned(),
                        vout: 0,
                        value: 80_000,
                        address: None,
                    },
                    BtcUtxo {
                        txid: "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
                            .to_owned(),
                        vout: 1,
                        value: 40_000,
                        address: None,
                    },
                ],
                "1BoatSLRHtKNngkdXEeobR76b53LETtpyT".to_owned(),
                100_000,
                5_000,
            )
            .unwrap();

            assert!(btc.starts_with("0200000002"));
            assert_eq!(btc.matches("fdffffff").count(), 2);
            assert!(btc.ends_with("00000000"));
        });
    }

    #[test]
    fn vaulted_build_and_sign_btc_tx_uses_change_key_for_change_utxos() {
        with_test_appdata("sign-btc-change-utxo", || {
            let wallet = vaulted_restore_wallet(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("wrapper-password".to_owned()),
            )
            .unwrap();

            vaulted_build_and_sign_btc_tx(
                Zeroizing::new("wrapper-password".to_owned()),
                vec![BtcUtxo {
                    txid: "1111111111111111111111111111111111111111111111111111111111111111"
                        .to_owned(),
                    vout: 0,
                    value: 120_000,
                    address: None,
                }],
                "1BoatSLRHtKNngkdXEeobR76b53LETtpyT".to_owned(),
                50_000,
                5_000,
            )
            .unwrap();

            let change_address =
                vaulted_tracked_btc_addresses(Zeroizing::new("wrapper-password".to_owned()))
                    .unwrap()
                    .into_iter()
                    .find(|address| address != &wallet.btc_address)
                    .unwrap();
            let raw_tx = vaulted_build_and_sign_btc_tx(
                Zeroizing::new("wrapper-password".to_owned()),
                vec![BtcUtxo {
                    txid: "2222222222222222222222222222222222222222222222222222222222222222"
                        .to_owned(),
                    vout: 0,
                    value: 65_000,
                    address: Some(change_address.clone()),
                }],
                "1BoatSLRHtKNngkdXEeobR76b53LETtpyT".to_owned(),
                50_000,
                3_000,
            )
            .unwrap();

            assert_eq!(
                p2pkh_pubkey_hash_from_first_input(&raw_tx),
                p2pkh_payload_from_address(&change_address)
            );
        });
    }

    #[test]
    fn vaulted_build_and_sign_ltc_tx_returns_expected_raw_tx_hex() {
        with_test_appdata("sign-ltc", || {
            let restored = vaulted_restore_wallet(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("wrapper-password".to_owned()),
            )
            .unwrap();

            let ltc = vaulted_build_and_sign_ltc_tx(
                Zeroizing::new("wrapper-password".to_owned()),
                vec![
                    BtcUtxo {
                        txid: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                            .to_owned(),
                        vout: 0,
                        value: 90_000,
                        address: None,
                    },
                    BtcUtxo {
                        txid: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
                            .to_owned(),
                        vout: 1,
                        value: 30_000,
                        address: None,
                    },
                ],
                restored.ltc_address.clone(),
                100_000,
                4_000,
            )
            .unwrap();

            assert!(ltc.starts_with("0200000002"));
            assert_eq!(ltc.matches("fdffffff").count(), 2);
            assert!(ltc.ends_with("00000000"));
        });
    }

    #[test]
    fn vaulted_build_and_sign_ltc_tx_uses_change_key_for_change_utxos() {
        with_test_appdata("sign-ltc-change-utxo", || {
            let restored = vaulted_restore_wallet(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("wrapper-password".to_owned()),
            )
            .unwrap();

            vaulted_build_and_sign_ltc_tx(
                Zeroizing::new("wrapper-password".to_owned()),
                vec![BtcUtxo {
                    txid: "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
                        .to_owned(),
                    vout: 0,
                    value: 120_000,
                    address: None,
                }],
                restored.ltc_address.clone(),
                50_000,
                5_000,
            )
            .unwrap();

            let change_address =
                vaulted_tracked_ltc_addresses(Zeroizing::new("wrapper-password".to_owned()))
                    .unwrap()
                    .into_iter()
                    .find(|address| address != &restored.ltc_address)
                    .unwrap();
            let raw_tx = vaulted_build_and_sign_ltc_tx(
                Zeroizing::new("wrapper-password".to_owned()),
                vec![BtcUtxo {
                    txid: "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd"
                        .to_owned(),
                    vout: 0,
                    value: 65_000,
                    address: Some(change_address.clone()),
                }],
                restored.ltc_address,
                50_000,
                3_000,
            )
            .unwrap();

            assert_eq!(
                p2pkh_pubkey_hash_from_first_input(&raw_tx),
                p2pkh_payload_from_address(&change_address)
            );
        });
    }

    #[test]
    fn vaulted_sign_erc20_transfer_returns_expected_usdt_raw_tx_hex() {
        with_test_appdata("sign-usdt", || {
            vaulted_restore_wallet(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("wrapper-password".to_owned()),
            )
            .unwrap();

            let usdt = vaulted_sign_erc20_transfer(
                Zeroizing::new("wrapper-password".to_owned()),
                "0xdAC17F958D2ee523a2206206994597C13D831ec7",
                "0x1111111111111111111111111111111111111111".to_owned(),
                1_500_000,
                9,
                25_000_000_000,
                1,
            )
            .unwrap();

            assert_eq!(
                usdt,
                "02f8b101098505d21dba008505d21dba0082fde894dac17f958d2ee523a2206206994597c13d831ec780b844a9059cbb0000000000000000000000001111111111111111111111111111111111111111000000000000000000000000000000000000000000000000000000000016e360c001a0d95770c340a509922f33a473214a374821ed9a7671acaad43ad99091419c9c0ba00e0e9d87e94e4d174228cf707dc2f07898a905769a5a7687ffd5da3c69418f0b"
            );
        });
    }

    #[test]
    fn vaulted_sign_erc20_transfer_returns_expected_usdc_raw_tx_hex() {
        with_test_appdata("sign-usdc", || {
            vaulted_restore_wallet(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("wrapper-password".to_owned()),
            )
            .unwrap();

            let usdc = vaulted_sign_erc20_transfer(
                Zeroizing::new("wrapper-password".to_owned()),
                "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48",
                "0x2222222222222222222222222222222222222222".to_owned(),
                2_500_000,
                11,
                22_000_000_000,
                1,
            )
            .unwrap();

            assert_eq!(
                usdc,
                "02f8b1010b85051f4d5c0085051f4d5c0082fde894a0b86991c6218b36c1d19d4a2e9eb0ce3606eb4880b844a9059cbb000000000000000000000000222222222222222222222222222222222222222200000000000000000000000000000000000000000000000000000000002625a0c080a05811b5d613ecedd2233177a56cf0e491ff14c30ff136b241009b17c7f2b843b0a051c087373b49ae894bb61d6119069e534d4fd0506b1ecbca4f8c297ebf991ae1"
            );
        });
    }

    #[test]
    fn vaulted_sign_solana_transfer_returns_expected_base58_tx() {
        with_test_appdata("sign-sol", || {
            vaulted_restore_wallet(
                Zeroizing::new(
                    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                        .to_owned(),
                ),
                Zeroizing::new("wrapper-password".to_owned()),
            )
            .unwrap();

            let sol = vaulted_sign_solana_transfer(
                Zeroizing::new("wrapper-password".to_owned()),
                "11111111111111111111111111111112".to_owned(),
                123_456,
                "SysvarC1ock11111111111111111111111111111111".to_owned(),
            )
            .unwrap();

            assert_eq!(
                sol,
                "3sJ4SyGT6ckydpRg6SwkiyLwu7uTNXiGBvc1SBWbT19vqxFvZX6hEByc4725HSWubyjWyz2zMWr6UG1Mb1WFCcivSvfVrPJ9hSAcYFLrabV5SnZA1LyDC5qWQUF836sTpQuBCQyJd2aq5tX5c8u9d6SYHxS2qv4gneppKVmuXShRRdJtkj84QPeFuuR3Jd4VZocBRTKwSK5VHmzbWhnmjSWvNgYRyJjdmo6RWm5QtaMtKEFaAXJ7SSDLXEyEZe6rihGKcxY4BZFA4aV8K4XRACngPuV7KBFVr3XQs"
            );
        });
    }
}
