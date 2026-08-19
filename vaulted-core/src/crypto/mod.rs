use std::str::FromStr;

use bip39::Mnemonic;
use bitcoin::{
    Address, Amount, CompressedPublicKey, Network, OutPoint, Psbt, PublicKey, ScriptBuf, Sequence,
    Transaction, TxIn, TxOut, Txid, Witness, absolute,
    bip32::{ChildNumber, DerivationPath, Xpriv, Xpub},
    consensus::encode::serialize_hex,
    key::Secp256k1,
    script::{Builder, PushBytesBuf},
    sighash::{EcdsaSighashType, Prevouts, SighashCache, TapSighashType},
    taproot::TapTweakHash,
    transaction::Version,
};
use bs58;
use ed25519_dalek::{Signer as DalekSigner, SigningKey};
use hmac::{Hmac, Mac};
use rand::{TryRngCore, rngs::OsRng};
use ripemd::Ripemd160;
use rlp::RlpStream;
use secp256k1::{
    All, Keypair, Message, PublicKey as Secp256k1PublicKey, SecretKey,
    XOnlyPublicKey as Secp256k1XOnlyPublicKey, ecdsa::RecoverableSignature,
};
use sha2::{Sha256, Sha512};
use sha3::{Digest, Keccak256};
use solana_program::pubkey::Pubkey;
use thiserror::Error;
use zeroize::Zeroizing;

const MASTER_KEY_ENCODED_LEN: usize = 78;
const BITCOIN_BIP44_PATH: &str = "m/44'/0'/0'/0/0";
const BITCOIN_BIP84_PATH: &str = "m/84'/0'/0'/0/0";
const BITCOIN_BIP86_PATH: &str = "m/86'/0'/0'/0/0";
const ETHEREUM_BIP44_PATH: &str = "m/44'/60'/0'/0/0";
const LITECOIN_BIP44_PATH: &str = "m/44'/2'/0'/0/0";
const SOLANA_BIP44_PATH: [u32; 4] = [44, 501, 0, 0];
const ENABLE_RBF_NO_LOCKTIME: Sequence = Sequence(0xFFFF_FFFD);

pub enum WordCount {
    Twelve,
    TwentyFour,
}

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("invalid BIP39 mnemonic")]
    InvalidMnemonic,
    #[error("invalid derivation path: {0}")]
    InvalidDerivationPath(String),
    #[error("invalid bitcoin address: {0}")]
    InvalidBitcoinAddress(String),
    #[error("invalid ethereum address: {0}")]
    InvalidEthereumAddress(String),
    #[error("invalid txid: {0}")]
    InvalidTxid(String),
    #[error("hex decode error: {0}")]
    Hex(#[from] hex::FromHexError),
    #[error("bip39 error: {0}")]
    Bip39(#[from] bip39::Error),
    #[error("bip32 error: {0}")]
    Bip32(#[from] bitcoin::bip32::Error),
    #[error("psbt error: {0}")]
    Psbt(#[from] bitcoin::psbt::Error),
    #[error("bitcoin sighash error: {0}")]
    BitcoinSighash(#[from] bitcoin::sighash::P2wpkhError),
    #[error("insufficient funds: amount {amount_sat} > utxo value {utxo_value_sat}")]
    InsufficientFunds {
        amount_sat: u64,
        utxo_value_sat: u64,
    },
    #[error("insufficient funds: amount {amount_sat} + fee {fee_sat} > available {available_sat}")]
    InsufficientFundsForFee {
        amount_sat: u64,
        fee_sat: u64,
        available_sat: u64,
    },
    #[error("secp256k1 error: {0}")]
    Secp256k1(String),
}

/// Long-lived master key storage inside the Rust layer.
///
/// We persist only the BIP32-encoded xpriv bytes so the in-memory representation
/// can be zeroed on drop instead of keeping a non-zeroizing key struct alive.
pub struct MasterKey {
    encoded_xpriv: Zeroizing<[u8; MASTER_KEY_ENCODED_LEN]>,
    seed_bytes: Zeroizing<[u8; 64]>,
}

pub struct DerivedAddresses {
    pub bitcoin: String,
    pub bitcoin_segwit: String,
    pub bitcoin_taproot: String,
    pub ethereum: String,
    pub solana: String,
    pub litecoin: String,
}

pub struct BitcoinUtxo {
    pub txid: String,
    pub vout: u32,
    pub value_sat: u64,
    pub script_pubkey_hex: String,
}

pub struct SpendableBitcoinUtxo {
    pub txid: String,
    pub vout: u32,
    pub value_sat: u64,
}

pub struct OwnedBitcoinSigningUtxo {
    pub txid: String,
    pub vout: u32,
    pub value_sat: u64,
    pub owner_address: String,
    pub owner_private_key: Zeroizing<[u8; 32]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitcoinAddressType {
    Legacy,
    Segwit,
    Taproot,
}

pub fn derive_bitcoin_address_from_xpub(
    extended_public_key: &str,
) -> Result<(String, BitcoinAddressType), CryptoError> {
    let (normalized, address_type) = normalize_bitcoin_xpub(extended_public_key)?;
    let secp = Secp256k1::new();
    let xpub = Xpub::from_str(&normalized)?;
    let path = [
        ChildNumber::Normal { index: 0 },
        ChildNumber::Normal { index: 0 },
    ];
    let child = xpub.derive_pub(&secp, &path)?;
    let public_key = child.public_key;
    let address = match address_type {
        BitcoinAddressType::Legacy => {
            Address::p2pkh(PublicKey::new(public_key), Network::Bitcoin).to_string()
        }
        BitcoinAddressType::Segwit => {
            Address::p2wpkh(&CompressedPublicKey(public_key), Network::Bitcoin).to_string()
        }
        BitcoinAddressType::Taproot => {
            let internal_key = Secp256k1XOnlyPublicKey::from(public_key);
            Address::p2tr(&secp, internal_key, None, Network::Bitcoin).to_string()
        }
    };
    Ok((address, address_type))
}

fn normalize_bitcoin_xpub(value: &str) -> Result<(String, BitcoinAddressType), CryptoError> {
    let trimmed = value.trim();
    let address_type = if trimmed.starts_with("zpub") || trimmed.starts_with("vpub") {
        BitcoinAddressType::Segwit
    } else if trimmed.starts_with("trpub") || trimmed.starts_with("tpub") {
        BitcoinAddressType::Taproot
    } else {
        BitcoinAddressType::Legacy
    };
    if trimmed.starts_with("xpub") {
        return Ok((trimmed.to_owned(), address_type));
    }

    let mut data = bs58::decode(trimmed)
        .with_check(None)
        .into_vec()
        .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
    if data.len() < 4 {
        return Err(CryptoError::Secp256k1("invalid xpub payload".to_owned()));
    }
    data[0..4].copy_from_slice(&[0x04, 0x88, 0xb2, 0x1e]);
    Ok((bs58::encode(data).with_check().into_string(), address_type))
}

fn clone_private_key(key: &Zeroizing<[u8; 32]>) -> Zeroizing<[u8; 32]> {
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&key[..]);
    Zeroizing::new(bytes)
}

impl BitcoinAddressType {
    pub fn from_label(value: &str) -> Self {
        match value {
            "segwit" => Self::Segwit,
            "taproot" => Self::Taproot,
            _ => Self::Legacy,
        }
    }
}

pub struct BitcoinSigningRequest {
    pub utxo: BitcoinUtxo,
    pub recipient_address: String,
    pub amount_sat: u64,
}

pub struct EthereumEip1559SigningRequest {
    pub chain_id: u64,
    pub nonce: u64,
    pub gas_limit: u64,
    pub max_priority_fee_per_gas: u128,
    pub max_fee_per_gas: u128,
    pub recipient_address: String,
    pub value_wei: u128,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplTransferSigningRequest {
    pub mint_address: String,
    pub recipient_owner_address: String,
    pub amount: u64,
    pub recent_blockhash: String,
    pub create_recipient_associated_token_account: bool,
    pub compute_unit_price_microlamports: u64,
    pub compute_unit_limit: u32,
}

pub fn ethereum_mainnet_transfer_request(
    chain_id: u64,
    nonce: u64,
    gas_price_wei: u128,
    recipient_address: String,
    value_wei: u128,
) -> EthereumEip1559SigningRequest {
    EthereumEip1559SigningRequest {
        chain_id,
        nonce,
        gas_limit: 21_000,
        max_priority_fee_per_gas: gas_price_wei,
        max_fee_per_gas: gas_price_wei,
        recipient_address,
        value_wei,
        data: Vec::new(),
    }
}

pub fn ethereum_mainnet_transfer_request_eip1559(
    chain_id: u64,
    nonce: u64,
    max_priority_fee_per_gas: u128,
    max_fee_per_gas: u128,
    recipient_address: String,
    value_wei: u128,
) -> EthereumEip1559SigningRequest {
    EthereumEip1559SigningRequest {
        chain_id,
        nonce,
        gas_limit: 21_000,
        max_priority_fee_per_gas,
        max_fee_per_gas,
        recipient_address,
        value_wei,
        data: Vec::new(),
    }
}

pub fn erc20_mainnet_transfer_request(
    chain_id: u64,
    nonce: u64,
    gas_price_wei: u128,
    token_contract: String,
    recipient_address: String,
    amount_smallest_unit: u128,
) -> Result<EthereumEip1559SigningRequest, CryptoError> {
    let recipient = parse_ethereum_address(&recipient_address)?;
    let mut data = Vec::with_capacity(4 + 32 + 32);
    data.extend_from_slice(&[0xa9, 0x05, 0x9c, 0xbb]);
    data.extend_from_slice(&left_pad_32(&recipient));
    data.extend_from_slice(&left_pad_32(&amount_smallest_unit.to_be_bytes()));

    Ok(EthereumEip1559SigningRequest {
        chain_id,
        nonce,
        gas_limit: 65_000,
        max_priority_fee_per_gas: gas_price_wei,
        max_fee_per_gas: gas_price_wei,
        recipient_address: token_contract,
        value_wei: 0,
        data,
    })
}

pub fn erc20_mainnet_transfer_request_eip1559(
    chain_id: u64,
    nonce: u64,
    max_priority_fee_per_gas: u128,
    max_fee_per_gas: u128,
    token_contract: String,
    recipient_address: String,
    amount_smallest_unit: u128,
) -> Result<EthereumEip1559SigningRequest, CryptoError> {
    let recipient = parse_ethereum_address(&recipient_address)?;
    let mut data = Vec::with_capacity(4 + 32 + 32);
    data.extend_from_slice(&[0xa9, 0x05, 0x9c, 0xbb]);
    data.extend_from_slice(&left_pad_32(&recipient));
    data.extend_from_slice(&left_pad_32(&amount_smallest_unit.to_be_bytes()));

    Ok(EthereumEip1559SigningRequest {
        chain_id,
        nonce,
        gas_limit: 65_000,
        max_priority_fee_per_gas,
        max_fee_per_gas,
        recipient_address: token_contract,
        value_wei: 0,
        data,
    })
}

pub fn generate_mnemonic(word_count: WordCount) -> Result<Zeroizing<String>, CryptoError> {
    let entropy_len = match word_count {
        WordCount::Twelve => 16,
        WordCount::TwentyFour => 32,
    };

    let mut entropy = Zeroizing::new(vec![0u8; entropy_len]);
    OsRng
        .try_fill_bytes(&mut entropy)
        .expect("OS RNG should not fail");

    let mnemonic = Mnemonic::from_entropy(&entropy)?;
    Ok(Zeroizing::new(mnemonic.to_string()))
}

pub fn validate_mnemonic(phrase: &str) -> bool {
    phrase.parse::<Mnemonic>().is_ok()
}

pub fn validate_eth_address(address: &str) -> Result<(), CryptoError> {
    let normalized = address
        .strip_prefix("0x")
        .ok_or_else(|| CryptoError::InvalidEthereumAddress(address.to_owned()))?;
    if normalized.len() != 40
        || !normalized
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return Err(CryptoError::InvalidEthereumAddress(address.to_owned()));
    }

    let has_lower = normalized
        .chars()
        .any(|character| character.is_ascii_lowercase());
    let has_upper = normalized
        .chars()
        .any(|character| character.is_ascii_uppercase());
    if has_lower && has_upper {
        let bytes = hex::decode(normalized.to_ascii_lowercase())?;
        if to_eip55_checksum(&bytes) != address {
            return Err(CryptoError::InvalidEthereumAddress(address.to_owned()));
        }
    }

    Ok(())
}

pub fn mnemonic_to_seed(
    phrase: &str,
    passphrase: &str,
) -> Result<Zeroizing<[u8; 64]>, CryptoError> {
    let phrase_buf = Zeroizing::new(phrase.to_owned());
    let passphrase_buf = Zeroizing::new(passphrase.to_owned());
    let mnemonic = phrase_buf
        .parse::<Mnemonic>()
        .map_err(|_| CryptoError::InvalidMnemonic)?;

    Ok(Zeroizing::new(mnemonic.to_seed(passphrase_buf.as_str())))
}

pub fn derive_master_key(seed: &Zeroizing<[u8; 64]>) -> Result<MasterKey, CryptoError> {
    let master = Xpriv::new_master(Network::Bitcoin, &seed[..])?;
    Ok(MasterKey {
        encoded_xpriv: Zeroizing::new(master.encode()),
        seed_bytes: Zeroizing::new(**seed),
    })
}

pub fn generate_wallet(
    word_count: WordCount,
) -> Result<(Zeroizing<String>, DerivedAddresses), CryptoError> {
    let mnemonic = generate_mnemonic(word_count)?;
    let seed = mnemonic_to_seed(mnemonic.as_str(), "")?;
    let master = derive_master_key(&seed)?;

    Ok((
        mnemonic,
        DerivedAddresses {
            bitcoin: master.derive_bitcoin_address()?,
            bitcoin_segwit: master.derive_bitcoin_segwit_address()?,
            bitcoin_taproot: master.derive_bitcoin_taproot_address()?,
            ethereum: master.derive_ethereum_address()?,
            solana: master.derive_solana_address()?,
            litecoin: master.derive_litecoin_address()?,
        },
    ))
}

pub fn sign_bitcoin_psbt(
    request: &BitcoinSigningRequest,
    derived_private_key: Zeroizing<[u8; 32]>,
) -> Result<String, CryptoError> {
    let secp = Secp256k1::new();
    let secret_key = SecretKey::from_slice(&derived_private_key[..])
        .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
    let public_key = PublicKey::new(Secp256k1PublicKey::from_secret_key(&secp, &secret_key));

    let utxo_script = ScriptBuf::from_bytes(hex::decode(&request.utxo.script_pubkey_hex)?);
    let recipient_address = parse_bitcoin_address(&request.recipient_address)?;

    if request.amount_sat > request.utxo.value_sat {
        return Err(CryptoError::InsufficientFunds {
            amount_sat: request.amount_sat,
            utxo_value_sat: request.utxo.value_sat,
        });
    }

    let txid = Txid::from_str(&request.utxo.txid)
        .map_err(|_| CryptoError::InvalidTxid(request.utxo.txid.clone()))?;
    let unsigned_tx = Transaction {
        version: Version::TWO,
        lock_time: absolute::LockTime::ZERO,
        input: vec![TxIn {
            previous_output: OutPoint {
                txid,
                vout: request.utxo.vout,
            },
            script_sig: ScriptBuf::new(),
            sequence: Sequence::MAX,
            witness: Witness::default(),
        }],
        output: vec![TxOut {
            value: Amount::from_sat(request.amount_sat),
            script_pubkey: recipient_address.script_pubkey(),
        }],
    };

    let mut psbt = Psbt::from_unsigned_tx(unsigned_tx.clone())?;
    psbt.inputs[0].witness_utxo = Some(TxOut {
        value: Amount::from_sat(request.utxo.value_sat),
        script_pubkey: utxo_script.clone(),
    });

    let sighash = SighashCache::new(&unsigned_tx)
        .legacy_signature_hash(0, &utxo_script, EcdsaSighashType::All.to_u32())
        .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
    let message = Message::from_digest_slice(sighash.as_ref())
        .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
    let signature = secp.sign_ecdsa(&message, &secret_key);

    let mut final_tx = unsigned_tx;
    let script_sig = build_p2pkh_script_sig(&signature, &public_key)?;
    psbt.inputs[0].final_script_sig = Some(script_sig.clone());
    final_tx.input[0].script_sig = script_sig;

    Ok(serialize_hex(&final_tx))
}

pub fn build_and_sign_btc_tx(
    own_address: &str,
    change_address: Option<&str>,
    utxos: &[SpendableBitcoinUtxo],
    recipient: &str,
    amount_sat: u64,
    fee_sat: u64,
    derived_private_key: Zeroizing<[u8; 32]>,
) -> Result<String, CryptoError> {
    let owned_utxos = utxos
        .iter()
        .map(|utxo| OwnedBitcoinSigningUtxo {
            txid: utxo.txid.clone(),
            vout: utxo.vout,
            value_sat: utxo.value_sat,
            owner_address: own_address.to_owned(),
            owner_private_key: clone_private_key(&derived_private_key),
        })
        .collect::<Vec<_>>();
    build_and_sign_btc_tx_with_owned_inputs(
        change_address,
        &owned_utxos,
        recipient,
        amount_sat,
        fee_sat,
    )
}

pub fn build_and_sign_btc_tx_with_owned_inputs(
    change_address: Option<&str>,
    utxos: &[OwnedBitcoinSigningUtxo],
    recipient: &str,
    amount_sat: u64,
    fee_sat: u64,
) -> Result<String, CryptoError> {
    let recipient_address = parse_bitcoin_address(recipient)?;
    let fallback_change_address = utxos
        .first()
        .map(|utxo| utxo.owner_address.as_str())
        .ok_or(CryptoError::InsufficientFunds {
            amount_sat,
            utxo_value_sat: 0,
        })?;
    let change_script_pubkey =
        parse_bitcoin_address(change_address.unwrap_or(fallback_change_address))?.script_pubkey();

    let total_input_sat: u64 = utxos.iter().map(|utxo| utxo.value_sat).sum();
    let required_sat =
        amount_sat
            .checked_add(fee_sat)
            .ok_or(CryptoError::InsufficientFundsForFee {
                amount_sat,
                fee_sat,
                available_sat: total_input_sat,
            })?;
    if required_sat > total_input_sat {
        return Err(CryptoError::InsufficientFundsForFee {
            amount_sat,
            fee_sat,
            available_sat: total_input_sat,
        });
    }

    let change_sat = total_input_sat - required_sat;
    let mut outputs = vec![TxOut {
        value: Amount::from_sat(amount_sat),
        script_pubkey: recipient_address.script_pubkey(),
    }];
    if change_sat >= 546 {
        outputs.push(TxOut {
            value: Amount::from_sat(change_sat),
            script_pubkey: change_script_pubkey,
        });
    }

    let mut transaction = Transaction {
        version: Version::TWO,
        lock_time: absolute::LockTime::ZERO,
        input: utxos
            .iter()
            .map(|utxo| {
                Ok(TxIn {
                    previous_output: OutPoint {
                        txid: Txid::from_str(&utxo.txid)
                            .map_err(|_| CryptoError::InvalidTxid(utxo.txid.clone()))?,
                        vout: utxo.vout,
                    },
                    script_sig: ScriptBuf::new(),
                    sequence: ENABLE_RBF_NO_LOCKTIME,
                    witness: Witness::default(),
                })
            })
            .collect::<Result<Vec<_>, CryptoError>>()?,
        output: outputs,
    };

    let secp = Secp256k1::new();
    let prepared_inputs = utxos
        .iter()
        .map(|utxo| {
            let secret_key = SecretKey::from_slice(&utxo.owner_private_key[..])
                .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
            let public_key =
                PublicKey::new(Secp256k1PublicKey::from_secret_key(&secp, &secret_key));
            Ok((
                parse_bitcoin_address(&utxo.owner_address)?.script_pubkey(),
                secret_key,
                public_key,
                utxo.owner_address.starts_with("bc1q"),
                utxo.owner_address.starts_with("bc1p"),
            ))
        })
        .collect::<Result<Vec<_>, CryptoError>>()?;
    let prevouts = utxos
        .iter()
        .zip(prepared_inputs.iter())
        .map(|(utxo, (script_pubkey, _, _, _, _))| TxOut {
            value: Amount::from_sat(utxo.value_sat),
            script_pubkey: script_pubkey.clone(),
        })
        .collect::<Vec<_>>();

    for (index, utxo) in utxos.iter().enumerate() {
        let (owner_script_pubkey, secret_key, public_key, is_segwit, is_taproot) =
            &prepared_inputs[index];
        if *is_taproot {
            let keypair = Keypair::from_secret_key(&secp, secret_key);
            let (internal_key, _) = Secp256k1XOnlyPublicKey::from_keypair(&keypair);
            let tweak = TapTweakHash::from_key_and_tweak(internal_key, None);
            let tweaked_keypair = keypair
                .add_xonly_tweak(&secp, &tweak.to_scalar())
                .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
            let sighash = SighashCache::new(&transaction)
                .taproot_key_spend_signature_hash(
                    index,
                    &Prevouts::All(&prevouts),
                    TapSighashType::Default,
                )
                .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
            let message = Message::from(sighash);
            let signature = secp.sign_schnorr_with_aux_rand(&message, &tweaked_keypair, &[0u8; 32]);
            transaction.input[index].witness = Witness::from_slice(&[signature.as_ref()]);
        } else if *is_segwit {
            let compressed = Secp256k1PublicKey::from_secret_key(&secp, secret_key);
            let sighash = SighashCache::new(&transaction)
                .p2wpkh_signature_hash(
                    index,
                    owner_script_pubkey,
                    Amount::from_sat(utxo.value_sat),
                    EcdsaSighashType::All,
                )
                .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
            let message = Message::from_digest_slice(sighash.as_ref())
                .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
            let signature = bitcoin::ecdsa::Signature {
                signature: secp.sign_ecdsa(&message, secret_key),
                sighash_type: EcdsaSighashType::All,
            };
            transaction.input[index].witness = Witness::p2wpkh(&signature, &compressed);
        } else {
            let sighash = SighashCache::new(&transaction)
                .legacy_signature_hash(index, owner_script_pubkey, EcdsaSighashType::All.to_u32())
                .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
            let message = Message::from_digest_slice(sighash.as_ref())
                .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
            let signature = secp.sign_ecdsa(&message, secret_key);
            transaction.input[index].script_sig = build_p2pkh_script_sig(&signature, public_key)?;
        }
    }

    Ok(serialize_hex(&transaction))
}

pub fn build_and_sign_btc_tx_with_fee_rate(
    own_address: &str,
    change_address: Option<&str>,
    utxos: &[SpendableBitcoinUtxo],
    recipient: &str,
    amount_sat: u64,
    fee_rate_sat_per_vb: u64,
    derived_private_key: Zeroizing<[u8; 32]>,
) -> Result<String, CryptoError> {
    let owned_utxos = utxos
        .iter()
        .map(|utxo| OwnedBitcoinSigningUtxo {
            txid: utxo.txid.clone(),
            vout: utxo.vout,
            value_sat: utxo.value_sat,
            owner_address: own_address.to_owned(),
            owner_private_key: clone_private_key(&derived_private_key),
        })
        .collect::<Vec<_>>();
    build_and_sign_btc_tx_with_owned_inputs_fee_rate(
        change_address,
        &owned_utxos,
        recipient,
        amount_sat,
        fee_rate_sat_per_vb,
    )
}

pub fn build_and_sign_btc_tx_with_owned_inputs_fee_rate(
    change_address: Option<&str>,
    utxos: &[OwnedBitcoinSigningUtxo],
    recipient: &str,
    amount_sat: u64,
    fee_rate_sat_per_vb: u64,
) -> Result<String, CryptoError> {
    let input_vbytes = utxos
        .iter()
        .map(|utxo| {
            if utxo.owner_address.starts_with("bc1p") {
                58
            } else if utxo.owner_address.starts_with("bc1q") {
                68
            } else {
                148
            }
        })
        .sum::<u64>();
    let output_reference = change_address
        .or_else(|| utxos.first().map(|utxo| utxo.owner_address.as_str()))
        .ok_or(CryptoError::InsufficientFunds {
            amount_sat,
            utxo_value_sat: 0,
        })?;
    let output_vbytes = if output_reference.starts_with("bc1p") {
        43
    } else {
        34
    };
    let estimated_vbytes = input_vbytes + (2 * output_vbytes) + 10;
    let fee_sat = fee_rate_sat_per_vb.saturating_mul(estimated_vbytes);
    build_and_sign_btc_tx_with_owned_inputs(change_address, utxos, recipient, amount_sat, fee_sat)
}

pub fn build_and_sign_ltc_tx(
    own_address: &str,
    change_address: Option<&str>,
    utxos: &[SpendableBitcoinUtxo],
    recipient: &str,
    amount_sat: u64,
    fee_sat: u64,
    derived_private_key: Zeroizing<[u8; 32]>,
) -> Result<String, CryptoError> {
    let owned_utxos = utxos
        .iter()
        .map(|utxo| OwnedBitcoinSigningUtxo {
            txid: utxo.txid.clone(),
            vout: utxo.vout,
            value_sat: utxo.value_sat,
            owner_address: own_address.to_owned(),
            owner_private_key: clone_private_key(&derived_private_key),
        })
        .collect::<Vec<_>>();
    build_and_sign_ltc_tx_with_owned_inputs(
        change_address,
        &owned_utxos,
        recipient,
        amount_sat,
        fee_sat,
    )
}

pub fn build_and_sign_ltc_tx_with_owned_inputs(
    change_address: Option<&str>,
    utxos: &[OwnedBitcoinSigningUtxo],
    recipient: &str,
    amount_sat: u64,
    fee_sat: u64,
) -> Result<String, CryptoError> {
    let fallback_change_address = utxos
        .first()
        .map(|utxo| utxo.owner_address.as_str())
        .ok_or(CryptoError::InsufficientFunds {
            amount_sat,
            utxo_value_sat: 0,
        })?;
    let change_script_pubkey =
        litecoin_address_to_script_pubkey(change_address.unwrap_or(fallback_change_address))?;
    let recipient_script_pubkey = litecoin_address_to_script_pubkey(recipient)?;

    let total_input_sat: u64 = utxos.iter().map(|utxo| utxo.value_sat).sum();
    let required_sat =
        amount_sat
            .checked_add(fee_sat)
            .ok_or(CryptoError::InsufficientFundsForFee {
                amount_sat,
                fee_sat,
                available_sat: total_input_sat,
            })?;
    if required_sat > total_input_sat {
        return Err(CryptoError::InsufficientFundsForFee {
            amount_sat,
            fee_sat,
            available_sat: total_input_sat,
        });
    }

    let change_sat = total_input_sat - required_sat;
    let mut outputs = vec![TxOut {
        value: Amount::from_sat(amount_sat),
        script_pubkey: recipient_script_pubkey,
    }];
    if change_sat >= 546 {
        outputs.push(TxOut {
            value: Amount::from_sat(change_sat),
            script_pubkey: change_script_pubkey,
        });
    }

    let mut transaction = Transaction {
        version: Version::TWO,
        lock_time: absolute::LockTime::ZERO,
        input: utxos
            .iter()
            .map(|utxo| {
                Ok(TxIn {
                    previous_output: OutPoint {
                        txid: Txid::from_str(&utxo.txid)
                            .map_err(|_| CryptoError::InvalidTxid(utxo.txid.clone()))?,
                        vout: utxo.vout,
                    },
                    script_sig: ScriptBuf::new(),
                    sequence: ENABLE_RBF_NO_LOCKTIME,
                    witness: Witness::default(),
                })
            })
            .collect::<Result<Vec<_>, CryptoError>>()?,
        output: outputs,
    };

    let secp = Secp256k1::new();
    let prepared_inputs = utxos
        .iter()
        .map(|utxo| {
            let secret_key = SecretKey::from_slice(&utxo.owner_private_key[..])
                .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
            let public_key =
                PublicKey::new(Secp256k1PublicKey::from_secret_key(&secp, &secret_key));
            Ok((
                litecoin_address_to_script_pubkey(&utxo.owner_address)?,
                secret_key,
                public_key,
            ))
        })
        .collect::<Result<Vec<_>, CryptoError>>()?;

    for (index, (owner_script_pubkey, secret_key, public_key)) in prepared_inputs.iter().enumerate()
    {
        let sighash = SighashCache::new(&transaction)
            .legacy_signature_hash(index, owner_script_pubkey, EcdsaSighashType::All.to_u32())
            .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
        let message = Message::from_digest_slice(sighash.as_ref())
            .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
        let signature = secp.sign_ecdsa(&message, secret_key);
        transaction.input[index].script_sig = build_p2pkh_script_sig(&signature, public_key)?;
    }

    Ok(serialize_hex(&transaction))
}

pub fn sign_ethereum_eip1559(
    request: &EthereumEip1559SigningRequest,
    derived_private_key: Zeroizing<[u8; 32]>,
) -> Result<String, CryptoError> {
    let secp = Secp256k1::new();
    let secret_key = SecretKey::from_slice(&derived_private_key[..])
        .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
    let recipient = parse_ethereum_address(&request.recipient_address)?;

    let signing_payload = ethereum_eip1559_signing_payload(request, &recipient);
    let digest = Keccak256::digest(&signing_payload);
    let message = Message::from_digest_slice(digest.as_ref())
        .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
    let signature = secp.sign_ecdsa_recoverable(&message, &secret_key);

    Ok(hex::encode(ethereum_signed_transaction_bytes(
        request, &recipient, &signature,
    )?))
}

pub fn sign_solana_transfer(
    derived_private_key: Zeroizing<[u8; 32]>,
    recipient_address: &str,
    lamports: u64,
    recent_blockhash: &str,
) -> Result<String, CryptoError> {
    sign_solana_transfer_with_priority_fee(
        derived_private_key,
        recipient_address,
        lamports,
        recent_blockhash,
        0,
        0,
    )
}

pub fn sign_solana_transfer_with_priority_fee(
    derived_private_key: Zeroizing<[u8; 32]>,
    recipient_address: &str,
    lamports: u64,
    recent_blockhash: &str,
    compute_unit_price_microlamports: u64,
    compute_unit_limit: u32,
) -> Result<String, CryptoError> {
    let signing_key = SigningKey::from_bytes(&derived_private_key);
    let sender = signing_key.verifying_key().to_bytes();
    let recipient = decode_base58_32(recipient_address)
        .map_err(|_| CryptoError::InvalidDerivationPath("invalid solana recipient".to_owned()))?;
    let blockhash = decode_base58_32(recent_blockhash)
        .map_err(|_| CryptoError::InvalidDerivationPath("invalid solana blockhash".to_owned()))?;
    let system_program = decode_base58_32("11111111111111111111111111111111")
        .map_err(|_| CryptoError::InvalidDerivationPath("invalid system program".to_owned()))?;
    let include_priority_fee = compute_unit_price_microlamports > 0;
    let compute_budget_program = if include_priority_fee {
        Some(
            decode_base58_32("ComputeBudget111111111111111111111111111111").map_err(|_| {
                CryptoError::InvalidDerivationPath("invalid compute budget program".to_owned())
            })?,
        )
    } else {
        None
    };

    let mut message = Vec::new();
    message.extend_from_slice(&[1, 0, if include_priority_fee { 2 } else { 1 }]);
    encode_shortvec(if include_priority_fee { 4 } else { 3 }, &mut message);
    message.extend_from_slice(&sender);
    message.extend_from_slice(&recipient);
    message.extend_from_slice(&system_program);
    if let Some(program) = compute_budget_program {
        message.extend_from_slice(&program);
    }
    message.extend_from_slice(&blockhash);
    encode_shortvec(if include_priority_fee { 3 } else { 1 }, &mut message);
    if include_priority_fee {
        message.push(3);
        encode_shortvec(0, &mut message);
        let mut limit_data = Vec::with_capacity(5);
        limit_data.push(2);
        limit_data.extend_from_slice(&compute_unit_limit.to_le_bytes());
        encode_shortvec(limit_data.len(), &mut message);
        message.extend_from_slice(&limit_data);

        message.push(3);
        encode_shortvec(0, &mut message);
        let mut price_data = Vec::with_capacity(9);
        price_data.push(3);
        price_data.extend_from_slice(&compute_unit_price_microlamports.to_le_bytes());
        encode_shortvec(price_data.len(), &mut message);
        message.extend_from_slice(&price_data);
    }
    message.push(2);
    encode_shortvec(2, &mut message);
    message.extend_from_slice(&[0, 1]);
    let mut instruction_data = Vec::with_capacity(12);
    instruction_data.extend_from_slice(&2u32.to_le_bytes());
    instruction_data.extend_from_slice(&lamports.to_le_bytes());
    encode_shortvec(instruction_data.len(), &mut message);
    message.extend_from_slice(&instruction_data);

    let signature = signing_key.sign(&message).to_bytes();
    let mut transaction = Vec::new();
    encode_shortvec(1, &mut transaction);
    transaction.extend_from_slice(&signature);
    transaction.extend_from_slice(&message);
    Ok(bs58::encode(transaction).into_string())
}

pub fn derive_associated_token_account(wallet_pubkey: &Pubkey, mint_pubkey: &Pubkey) -> Pubkey {
    spl_associated_token_account::get_associated_token_address(wallet_pubkey, mint_pubkey)
}

pub fn sign_spl_token_transfer(
    derived_private_key: Zeroizing<[u8; 32]>,
    request: &SplTransferSigningRequest,
) -> Result<String, CryptoError> {
    let signing_key = SigningKey::from_bytes(&derived_private_key);
    let sender = Pubkey::new_from_array(signing_key.verifying_key().to_bytes());
    let mint = Pubkey::from_str(&request.mint_address)
        .map_err(|_| CryptoError::InvalidDerivationPath("invalid spl mint".to_owned()))?;
    let recipient_owner = Pubkey::from_str(&request.recipient_owner_address)
        .map_err(|_| CryptoError::InvalidDerivationPath("invalid spl recipient".to_owned()))?;
    let blockhash = decode_base58_32(&request.recent_blockhash)
        .map_err(|_| CryptoError::InvalidDerivationPath("invalid solana blockhash".to_owned()))?;
    let source_ata = derive_associated_token_account(&sender, &mint);
    let recipient_ata = derive_associated_token_account(&recipient_owner, &mint);
    let token_program = spl_token::id();
    let associated_token_program = spl_associated_token_account::id();
    let system_program = Pubkey::from_str("11111111111111111111111111111111")
        .map_err(|_| CryptoError::InvalidDerivationPath("invalid system program".to_owned()))?;
    let rent_sysvar = Pubkey::from_str("SysvarRent111111111111111111111111111111111")
        .map_err(|_| CryptoError::InvalidDerivationPath("invalid rent sysvar".to_owned()))?;
    let compute_budget_program = Pubkey::from_str("ComputeBudget111111111111111111111111111111")
        .map_err(|_| {
            CryptoError::InvalidDerivationPath("invalid compute budget program".to_owned())
        })?;
    let include_priority_fee = request.compute_unit_price_microlamports > 0;

    let mut account_keys = vec![sender, source_ata, recipient_ata];
    if request.create_recipient_associated_token_account {
        account_keys.extend_from_slice(&[
            recipient_owner,
            mint,
            system_program,
            token_program,
            associated_token_program,
            rent_sysvar,
        ]);
    } else {
        account_keys.push(token_program);
    }
    if include_priority_fee {
        account_keys.push(compute_budget_program);
    }

    let readonly_unsigned_accounts = if request.create_recipient_associated_token_account {
        6 + u8::from(include_priority_fee)
    } else {
        1 + u8::from(include_priority_fee)
    };

    let mut message = Vec::new();
    message.extend_from_slice(&[1, 0, readonly_unsigned_accounts]);
    encode_shortvec(account_keys.len(), &mut message);
    for key in &account_keys {
        message.extend_from_slice(key.as_ref());
    }
    message.extend_from_slice(&blockhash);

    let instruction_count = usize::from(include_priority_fee) * 2
        + usize::from(request.create_recipient_associated_token_account)
        + 1;
    encode_shortvec(instruction_count, &mut message);

    if include_priority_fee {
        let compute_program_index = (account_keys.len() - 1) as u8;
        message.push(compute_program_index);
        encode_shortvec(0, &mut message);
        let mut limit_data = Vec::with_capacity(5);
        limit_data.push(2);
        limit_data.extend_from_slice(&request.compute_unit_limit.to_le_bytes());
        encode_shortvec(limit_data.len(), &mut message);
        message.extend_from_slice(&limit_data);

        message.push(compute_program_index);
        encode_shortvec(0, &mut message);
        let mut price_data = Vec::with_capacity(9);
        price_data.push(3);
        price_data.extend_from_slice(&request.compute_unit_price_microlamports.to_le_bytes());
        encode_shortvec(price_data.len(), &mut message);
        message.extend_from_slice(&price_data);
    }

    if request.create_recipient_associated_token_account {
        message.push(7);
        encode_shortvec(7, &mut message);
        message.extend_from_slice(&[0, 2, 3, 4, 5, 6, 8]);
        encode_shortvec(0, &mut message);
    }

    let token_program_index = if request.create_recipient_associated_token_account {
        6
    } else {
        3
    };
    message.push(token_program_index);
    encode_shortvec(3, &mut message);
    message.extend_from_slice(&[1, 2, 0]);
    let mut transfer_data = Vec::with_capacity(9);
    transfer_data.push(3);
    transfer_data.extend_from_slice(&request.amount.to_le_bytes());
    encode_shortvec(transfer_data.len(), &mut message);
    message.extend_from_slice(&transfer_data);

    let signature = signing_key.sign(&message).to_bytes();
    let mut transaction = Vec::new();
    encode_shortvec(1, &mut transaction);
    transaction.extend_from_slice(&signature);
    transaction.extend_from_slice(&message);
    Ok(bs58::encode(transaction).into_string())
}

impl MasterKey {
    pub fn derive_bitcoin_address(&self) -> Result<String, CryptoError> {
        let secp = Secp256k1::new();
        let child = self.derive_child_xpriv(BITCOIN_BIP44_PATH, &secp)?;
        let child_pub = Xpub::from_priv(&secp, &child).to_pub();
        Ok(Address::p2pkh(child_pub, Network::Bitcoin).to_string())
    }

    pub fn derive_bitcoin_segwit_address(&self) -> Result<String, CryptoError> {
        let secp = Secp256k1::new();
        let child = self.derive_child_xpriv(BITCOIN_BIP84_PATH, &secp)?;
        let public_key = Secp256k1PublicKey::from_secret_key(&secp, &child.private_key);
        let compressed = CompressedPublicKey(public_key);
        Ok(Address::p2wpkh(&compressed, Network::Bitcoin).to_string())
    }

    pub fn derive_bitcoin_taproot_address(&self) -> Result<String, CryptoError> {
        let secp = Secp256k1::new();
        let child = self.derive_child_xpriv(BITCOIN_BIP86_PATH, &secp)?;
        let keypair = Keypair::from_secret_key(&secp, &child.private_key);
        let (internal_key, _) = Secp256k1XOnlyPublicKey::from_keypair(&keypair);
        Ok(Address::p2tr(&secp, internal_key, None, Network::Bitcoin).to_string())
    }

    pub fn derive_bitcoin_change_address(
        &self,
        address_type: BitcoinAddressType,
        index: u32,
    ) -> Result<String, CryptoError> {
        let secp = Secp256k1::new();
        let path = match address_type {
            BitcoinAddressType::Legacy => format!("m/44'/0'/0'/1/{index}"),
            BitcoinAddressType::Segwit => format!("m/84'/0'/0'/1/{index}"),
            BitcoinAddressType::Taproot => format!("m/86'/0'/0'/1/{index}"),
        };
        let child = self.derive_child_xpriv(&path, &secp)?;
        let public_key = Secp256k1PublicKey::from_secret_key(&secp, &child.private_key);
        match address_type {
            BitcoinAddressType::Legacy => {
                Ok(Address::p2pkh(PublicKey::new(public_key), Network::Bitcoin).to_string())
            }
            BitcoinAddressType::Segwit => {
                Ok(Address::p2wpkh(&CompressedPublicKey(public_key), Network::Bitcoin).to_string())
            }
            BitcoinAddressType::Taproot => {
                let keypair = Keypair::from_secret_key(&secp, &child.private_key);
                let (internal_key, _) = Secp256k1XOnlyPublicKey::from_keypair(&keypair);
                Ok(Address::p2tr(&secp, internal_key, None, Network::Bitcoin).to_string())
            }
        }
    }

    pub fn derive_bitcoin_change_private_key(
        &self,
        address_type: BitcoinAddressType,
        index: u32,
    ) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
        let path = match address_type {
            BitcoinAddressType::Legacy => format!("m/44'/0'/0'/1/{index}"),
            BitcoinAddressType::Segwit => format!("m/84'/0'/0'/1/{index}"),
            BitcoinAddressType::Taproot => format!("m/86'/0'/0'/1/{index}"),
        };
        self.derive_private_key(&path)
    }

    pub fn derive_ethereum_address(&self) -> Result<String, CryptoError> {
        let secp = Secp256k1::new();
        let secret_key = self.derive_ethereum_private_key()?;
        let public_key = Secp256k1PublicKey::from_secret_key(
            &secp,
            &SecretKey::from_slice(&secret_key[..])
                .map_err(|err| CryptoError::Secp256k1(err.to_string()))?,
        );
        let uncompressed = public_key.serialize_uncompressed();

        let mut hash = Keccak256::new();
        hash.update(&uncompressed[1..]);
        let digest = hash.finalize();

        Ok(to_eip55_checksum(&digest[12..]))
    }

    pub fn derive_solana_address(&self) -> Result<String, CryptoError> {
        let private_key = self.derive_solana_private_key()?;
        let signing_key = SigningKey::from_bytes(&private_key);
        Ok(bs58::encode(signing_key.verifying_key().as_bytes()).into_string())
    }

    pub fn derive_litecoin_address(&self) -> Result<String, CryptoError> {
        let secp = Secp256k1::new();
        let child = self.derive_child_xpriv(LITECOIN_BIP44_PATH, &secp)?;
        let public_key = Secp256k1PublicKey::from_secret_key(&secp, &child.private_key);
        Ok(encode_p2pkh_base58(&public_key.serialize(), 0x30))
    }

    pub fn derive_litecoin_change_address(&self, index: u32) -> Result<String, CryptoError> {
        let secp = Secp256k1::new();
        let path = format!("m/44'/2'/0'/1/{index}");
        let child = self.derive_child_xpriv(&path, &secp)?;
        let public_key = Secp256k1PublicKey::from_secret_key(&secp, &child.private_key);
        Ok(encode_p2pkh_base58(&public_key.serialize(), 0x30))
    }

    pub fn derive_litecoin_private_key(&self) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
        self.derive_private_key(LITECOIN_BIP44_PATH)
    }

    pub fn derive_litecoin_change_private_key(
        &self,
        index: u32,
    ) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
        let path = format!("m/44'/2'/0'/1/{index}");
        self.derive_private_key(&path)
    }

    pub fn derive_bitcoin_private_key(&self) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
        self.derive_private_key(BITCOIN_BIP44_PATH)
    }

    pub fn derive_bitcoin_segwit_private_key(&self) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
        self.derive_private_key(BITCOIN_BIP84_PATH)
    }

    pub fn derive_bitcoin_taproot_private_key(&self) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
        self.derive_private_key(BITCOIN_BIP86_PATH)
    }

    pub fn derive_ethereum_private_key(&self) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
        self.derive_private_key(ETHEREUM_BIP44_PATH)
    }

    pub fn derive_solana_private_key(&self) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
        derive_slip10_ed25519_private_key(&self.seed_bytes, &SOLANA_BIP44_PATH)
    }

    pub fn sign_derived_bitcoin_psbt(
        &self,
        request: &BitcoinSigningRequest,
    ) -> Result<String, CryptoError> {
        sign_bitcoin_psbt(request, self.derive_bitcoin_private_key()?)
    }

    pub fn build_and_sign_derived_bitcoin_tx(
        &self,
        utxos: &[SpendableBitcoinUtxo],
        recipient: &str,
        amount_sat: u64,
        fee_sat: u64,
    ) -> Result<String, CryptoError> {
        build_and_sign_btc_tx(
            &self.derive_bitcoin_address()?,
            None,
            utxos,
            recipient,
            amount_sat,
            fee_sat,
            self.derive_bitcoin_private_key()?,
        )
    }

    pub fn build_and_sign_derived_bitcoin_tx_with_fee_rate(
        &self,
        utxos: &[SpendableBitcoinUtxo],
        recipient: &str,
        amount_sat: u64,
        fee_rate_sat_per_vb: u64,
    ) -> Result<String, CryptoError> {
        build_and_sign_btc_tx_with_fee_rate(
            &self.derive_bitcoin_address()?,
            None,
            utxos,
            recipient,
            amount_sat,
            fee_rate_sat_per_vb,
            self.derive_bitcoin_private_key()?,
        )
    }

    pub fn build_and_sign_derived_bitcoin_tx_with_options(
        &self,
        utxos: &[SpendableBitcoinUtxo],
        recipient: &str,
        amount_sat: u64,
        fee_rate_sat_per_vb: u64,
        address_type: BitcoinAddressType,
        change_index: u32,
    ) -> Result<String, CryptoError> {
        let receive = match address_type {
            BitcoinAddressType::Legacy => self.derive_bitcoin_address()?,
            BitcoinAddressType::Segwit => self.derive_bitcoin_segwit_address()?,
            BitcoinAddressType::Taproot => self.derive_bitcoin_taproot_address()?,
        };
        let change = self.derive_bitcoin_change_address(address_type, change_index)?;
        build_and_sign_btc_tx_with_fee_rate(
            &receive,
            Some(&change),
            utxos,
            recipient,
            amount_sat,
            fee_rate_sat_per_vb,
            match address_type {
                BitcoinAddressType::Legacy => self.derive_bitcoin_private_key()?,
                BitcoinAddressType::Segwit => self.derive_private_key(BITCOIN_BIP84_PATH)?,
                BitcoinAddressType::Taproot => self.derive_bitcoin_taproot_private_key()?,
            },
        )
    }

    pub fn sign_derived_ethereum_eip1559(
        &self,
        request: &EthereumEip1559SigningRequest,
    ) -> Result<String, CryptoError> {
        sign_ethereum_eip1559(request, self.derive_ethereum_private_key()?)
    }

    pub fn sign_derived_erc20_transfer(
        &self,
        token_contract: &str,
        recipient: &str,
        amount_smallest_unit: u128,
        nonce: u64,
        gas_price_wei: u128,
        chain_id: u64,
    ) -> Result<String, CryptoError> {
        let request = erc20_mainnet_transfer_request(
            chain_id,
            nonce,
            gas_price_wei,
            token_contract.to_owned(),
            recipient.to_owned(),
            amount_smallest_unit,
        )?;
        sign_ethereum_eip1559(&request, self.derive_ethereum_private_key()?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sign_derived_erc20_transfer_eip1559(
        &self,
        token_contract: &str,
        recipient: &str,
        amount_smallest_unit: u128,
        nonce: u64,
        max_priority_fee_per_gas: u128,
        max_fee_per_gas: u128,
        chain_id: u64,
    ) -> Result<String, CryptoError> {
        let request = erc20_mainnet_transfer_request_eip1559(
            chain_id,
            nonce,
            max_priority_fee_per_gas,
            max_fee_per_gas,
            token_contract.to_owned(),
            recipient.to_owned(),
            amount_smallest_unit,
        )?;
        sign_ethereum_eip1559(&request, self.derive_ethereum_private_key()?)
    }

    pub fn build_and_sign_derived_litecoin_tx(
        &self,
        utxos: &[SpendableBitcoinUtxo],
        recipient: &str,
        amount_sat: u64,
        fee_sat: u64,
    ) -> Result<String, CryptoError> {
        build_and_sign_ltc_tx(
            &self.derive_litecoin_address()?,
            None,
            utxos,
            recipient,
            amount_sat,
            fee_sat,
            self.derive_private_key(LITECOIN_BIP44_PATH)?,
        )
    }

    pub fn build_and_sign_derived_litecoin_tx_with_change(
        &self,
        utxos: &[SpendableBitcoinUtxo],
        recipient: &str,
        amount_sat: u64,
        fee_sat: u64,
        change_index: u32,
    ) -> Result<String, CryptoError> {
        let change = self.derive_litecoin_change_address(change_index)?;
        build_and_sign_ltc_tx(
            &self.derive_litecoin_address()?,
            Some(&change),
            utxos,
            recipient,
            amount_sat,
            fee_sat,
            self.derive_private_key(LITECOIN_BIP44_PATH)?,
        )
    }

    pub fn sign_derived_solana_transfer(
        &self,
        recipient: &str,
        lamports: u64,
        recent_blockhash: &str,
    ) -> Result<String, CryptoError> {
        sign_solana_transfer(
            self.derive_solana_private_key()?,
            recipient,
            lamports,
            recent_blockhash,
        )
    }

    pub fn sign_derived_solana_transfer_with_priority_fee(
        &self,
        recipient: &str,
        lamports: u64,
        recent_blockhash: &str,
        compute_unit_price_microlamports: u64,
        compute_unit_limit: u32,
    ) -> Result<String, CryptoError> {
        sign_solana_transfer_with_priority_fee(
            self.derive_solana_private_key()?,
            recipient,
            lamports,
            recent_blockhash,
            compute_unit_price_microlamports,
            compute_unit_limit,
        )
    }

    pub fn sign_derived_spl_token_transfer(
        &self,
        request: &SplTransferSigningRequest,
    ) -> Result<String, CryptoError> {
        sign_spl_token_transfer(self.derive_solana_private_key()?, request)
    }

    fn derive_private_key(&self, path: &str) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
        let secp = Secp256k1::new();
        let child = self.derive_child_xpriv(path, &secp)?;
        Ok(Zeroizing::new(child.private_key.secret_bytes()))
    }

    fn decode_xpriv(&self) -> Result<Xpriv, CryptoError> {
        Ok(Xpriv::decode(&self.encoded_xpriv[..])?)
    }

    fn derive_child_xpriv(&self, path: &str, secp: &Secp256k1<All>) -> Result<Xpriv, CryptoError> {
        let path = path
            .parse::<DerivationPath>()
            .map_err(|_| CryptoError::InvalidDerivationPath(path.to_owned()))?;
        let master = self.decode_xpriv()?;
        Ok(master.derive_priv(secp, &path)?)
    }
}

fn parse_bitcoin_address(address: &str) -> Result<Address, CryptoError> {
    Address::from_str(address)
        .map_err(|_| CryptoError::InvalidBitcoinAddress(address.to_owned()))?
        .require_network(Network::Bitcoin)
        .map_err(|_| CryptoError::InvalidBitcoinAddress(address.to_owned()))
}

fn parse_ethereum_address(address: &str) -> Result<[u8; 20], CryptoError> {
    let normalized = address.strip_prefix("0x").unwrap_or(address);
    let bytes = hex::decode(normalized)?;
    if bytes.len() != 20 {
        return Err(CryptoError::InvalidEthereumAddress(address.to_owned()));
    }

    let mut output = [0u8; 20];
    output.copy_from_slice(&bytes);
    Ok(output)
}

fn litecoin_address_to_script_pubkey(address: &str) -> Result<ScriptBuf, CryptoError> {
    let payload = bs58::decode(address)
        .into_vec()
        .map_err(|_| CryptoError::InvalidBitcoinAddress(address.to_owned()))?;
    if payload.len() != 25 {
        return Err(CryptoError::InvalidBitcoinAddress(address.to_owned()));
    }
    let checksum = Sha256::digest(Sha256::digest(&payload[..21]));
    if checksum[..4] != payload[21..25] {
        return Err(CryptoError::InvalidBitcoinAddress(address.to_owned()));
    }
    if payload[0] != 0x30 {
        return Err(CryptoError::InvalidBitcoinAddress(address.to_owned()));
    }
    let hash160 = &payload[1..21];
    let push = PushBytesBuf::try_from(hash160.to_vec())
        .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
    Ok(Builder::new()
        .push_opcode(bitcoin::opcodes::all::OP_DUP)
        .push_opcode(bitcoin::opcodes::all::OP_HASH160)
        .push_slice(push)
        .push_opcode(bitcoin::opcodes::all::OP_EQUALVERIFY)
        .push_opcode(bitcoin::opcodes::all::OP_CHECKSIG)
        .into_script())
}

fn build_p2pkh_script_sig(
    signature: &secp256k1::ecdsa::Signature,
    public_key: &PublicKey,
) -> Result<ScriptBuf, CryptoError> {
    let mut signature_plus_hash_type = signature.serialize_der().to_vec();
    signature_plus_hash_type.push(EcdsaSighashType::All as u8);

    let sig_push = PushBytesBuf::try_from(signature_plus_hash_type)
        .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;

    Ok(Builder::new()
        .push_slice(sig_push)
        .push_key(public_key)
        .into_script())
}

fn encode_p2pkh_base58(public_key_bytes: &[u8], version: u8) -> String {
    let sha_digest = Sha256::digest(public_key_bytes);
    let ripemd_digest = Ripemd160::digest(sha_digest);
    let mut payload = Vec::with_capacity(25);
    payload.push(version);
    payload.extend_from_slice(&ripemd_digest);
    let checksum = Sha256::digest(Sha256::digest(&payload));
    payload.extend_from_slice(&checksum[..4]);
    bs58::encode(payload).into_string()
}

fn derive_slip10_ed25519_private_key(
    seed: &[u8; 64],
    path: &[u32],
) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
    type HmacSha512 = Hmac<Sha512>;

    let mut mac = HmacSha512::new_from_slice(b"ed25519 seed")
        .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
    mac.update(seed);
    let mut output = mac.finalize().into_bytes();

    let mut key = [0u8; 32];
    key.copy_from_slice(&output[..32]);
    let mut chain_code = [0u8; 32];
    chain_code.copy_from_slice(&output[32..]);

    for index in path {
        let hardened = index | 0x8000_0000;
        let mut child_mac = HmacSha512::new_from_slice(&chain_code)
            .map_err(|err| CryptoError::Secp256k1(err.to_string()))?;
        child_mac.update(&[0]);
        child_mac.update(&key);
        child_mac.update(&hardened.to_be_bytes());
        output = child_mac.finalize().into_bytes();
        key.copy_from_slice(&output[..32]);
        chain_code.copy_from_slice(&output[32..]);
    }

    Ok(Zeroizing::new(key))
}

fn decode_base58_32(value: &str) -> Result<[u8; 32], bs58::decode::Error> {
    let bytes = bs58::decode(value).into_vec()?;
    if bytes.len() != 32 {
        return Err(bs58::decode::Error::BufferTooSmall);
    }
    let mut output = [0u8; 32];
    output.copy_from_slice(&bytes);
    Ok(output)
}

fn encode_shortvec(mut value: usize, out: &mut Vec<u8>) {
    loop {
        let mut elem = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(elem);
            break;
        } else {
            elem |= 0x80;
            out.push(elem);
        }
    }
}

fn left_pad_32(bytes: &[u8]) -> [u8; 32] {
    let mut padded = [0u8; 32];
    let copy_len = bytes.len().min(32);
    padded[32 - copy_len..].copy_from_slice(&bytes[bytes.len() - copy_len..]);
    padded
}

fn ethereum_eip1559_signing_payload(
    request: &EthereumEip1559SigningRequest,
    recipient: &[u8; 20],
) -> Vec<u8> {
    let mut stream = RlpStream::new_list(9);
    stream.append(&request.chain_id);
    stream.append(&request.nonce);
    stream.append(&request.max_priority_fee_per_gas);
    stream.append(&request.max_fee_per_gas);
    stream.append(&request.gas_limit);
    stream.append(&recipient.as_slice());
    stream.append(&request.value_wei);
    stream.append(&request.data);
    stream.begin_list(0);

    let encoded = stream.out();
    let mut payload = Vec::with_capacity(encoded.len() + 1);
    payload.push(0x02);
    payload.extend_from_slice(&encoded);
    payload
}

fn ethereum_signed_transaction_bytes(
    request: &EthereumEip1559SigningRequest,
    recipient: &[u8; 20],
    signature: &RecoverableSignature,
) -> Result<Vec<u8>, CryptoError> {
    let (recovery_id, compact_signature) = signature.serialize_compact();
    let y_parity = recovery_id.to_i32() as u8;
    let r = trim_big_endian(&compact_signature[..32]);
    let s = trim_big_endian(&compact_signature[32..]);

    let mut stream = RlpStream::new_list(12);
    stream.append(&request.chain_id);
    stream.append(&request.nonce);
    stream.append(&request.max_priority_fee_per_gas);
    stream.append(&request.max_fee_per_gas);
    stream.append(&request.gas_limit);
    stream.append(&recipient.as_slice());
    stream.append(&request.value_wei);
    stream.append(&request.data);
    stream.begin_list(0);
    stream.append(&y_parity);
    stream.append(&r.as_slice());
    stream.append(&s.as_slice());

    let encoded = stream.out();
    let mut raw = Vec::with_capacity(encoded.len() + 1);
    raw.push(0x02);
    raw.extend_from_slice(&encoded);
    Ok(raw)
}

fn trim_big_endian(bytes: &[u8]) -> Vec<u8> {
    let trimmed = bytes
        .iter()
        .skip_while(|byte| **byte == 0)
        .copied()
        .collect::<Vec<_>>();
    if trimmed.is_empty() { vec![0] } else { trimmed }
}

fn to_eip55_checksum(address_bytes: &[u8]) -> String {
    let lowercase = hex::encode(address_bytes);
    let mut hash = Keccak256::new();
    hash.update(lowercase.as_bytes());
    let checksum = hash.finalize();

    let mut output = String::with_capacity(42);
    output.push_str("0x");

    for (index, character) in lowercase.chars().enumerate() {
        if character.is_ascii_digit() {
            output.push(character);
            continue;
        }

        let nibble = if index % 2 == 0 {
            (checksum[index / 2] >> 4) & 0x0f
        } else {
            checksum[index / 2] & 0x0f
        };

        if nibble >= 8 {
            output.push(character.to_ascii_uppercase());
        } else {
            output.push(character);
        }
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use bitcoin::hashes::{Hash, hash160};
    use bitcoin::opcodes::all;

    fn reference_master() -> MasterKey {
        let seed = mnemonic_to_seed(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
            "TREZOR",
        )
        .unwrap();
        derive_master_key(&seed).unwrap()
    }

    #[test]
    fn generated_mnemonic_validates_and_derives_addresses() {
        let (mnemonic, addresses) =
            generate_wallet(WordCount::TwentyFour).expect("wallet generation should succeed");

        assert_eq!(mnemonic.split_whitespace().count(), 24);
        assert!(validate_mnemonic(mnemonic.as_str()));
        assert!(addresses.bitcoin.starts_with('1'));
        assert!(addresses.ethereum.starts_with("0x"));
        assert_eq!(addresses.ethereum.len(), 42);
    }

    #[test]
    fn bip39_vector_1_phrase_and_seed_match_reference() {
        let entropy = hex::decode("00000000000000000000000000000000").unwrap();
        let mnemonic = Mnemonic::from_entropy(&entropy).unwrap();

        assert_eq!(
            mnemonic.to_string(),
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
        );

        let mnemonic_string = mnemonic.to_string();
        let seed = mnemonic_to_seed(mnemonic_string.as_str(), "TREZOR").unwrap();
        assert_eq!(
            hex::encode(&seed[..]),
            "c55257c360c07c72029aebc1b53c05ed0362ada38ead3e3e9efa3708e5349553\
             1f09a6987599d18264c1e1c92f2cf141630c7a3c4ab7c81b2f001698e7463b04"
        );
    }

    #[test]
    fn master_key_derives_expected_address_shapes() {
        let master = reference_master();

        let bitcoin = master.derive_bitcoin_address().unwrap();
        let ethereum = master.derive_ethereum_address().unwrap();
        let solana = master.derive_solana_address().unwrap();
        let litecoin = master.derive_litecoin_address().unwrap();

        assert!(bitcoin.starts_with('1'));
        assert!(ethereum.starts_with("0x"));
        assert_eq!(ethereum.len(), 42);
        assert!(!solana.is_empty());
        assert!(litecoin.starts_with('L'));
    }

    #[test]
    fn bitcoin_psbt_signing_vector() {
        let master = reference_master();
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

        let request = BitcoinSigningRequest {
            utxo: BitcoinUtxo {
                txid: "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20".to_owned(),
                vout: 0,
                value_sat: 100_000,
                script_pubkey_hex: hex::encode(script_pubkey.as_bytes()),
            },
            recipient_address: "1BoatSLRHtKNngkdXEeobR76b53LETtpyT".to_owned(),
            amount_sat: 90_000,
        };

        let signed = sign_bitcoin_psbt(&request, private_key).unwrap();
        assert_eq!(
            signed,
            "0200000001201f1e1d1c1b1a191817161514131211100f0e0d0c0b0a090807060504030201000000006b483045022100bc4cb8dfe3a94de12ccc642e7733fa2b6cc74568ac0b9fd61b5b7dc8ace11804022025b105bffdb868125df29484277eb8300703a44be9955d7e5f875d712960abfd0121027440c6c46ec617a202f44bc886a249b10f98a8ff5d8a0aa56a350ab930a0ec79ffffffff01905f0100000000001976a9147680adec8eabcabac676be9e83854ade0bd22cdb88ac00000000"
        );
    }

    #[test]
    fn ethereum_eip1559_signing_vector() {
        let master = reference_master();
        let private_key = master.derive_ethereum_private_key().unwrap();

        let request = EthereumEip1559SigningRequest {
            chain_id: 1,
            nonce: 7,
            gas_limit: 21_000,
            max_priority_fee_per_gas: 1_500_000_000,
            max_fee_per_gas: 20_000_000_000,
            recipient_address: "0x3535353535353535353535353535353535353535".to_owned(),
            value_wei: 1_000_000_000_000_000u128,
            data: Vec::new(),
        };

        let signed = sign_ethereum_eip1559(&request, private_key).unwrap();
        assert_eq!(
            signed,
            "02f87201078459682f008504a817c80082520894353535353535353535353535353535353535353587038d7ea4c6800080c080a09edec4503c093ced89ab29587a0e0bf9c78ac6a6d50a6c60b4353e775a12af99a031996165ef71b7a703b5b8f870a2df40622eb80905ed44382b528f98d9d595a5"
        );
    }

    #[test]
    fn bitcoin_multi_input_signing_vector() {
        let master = reference_master();
        let signed = master
            .build_and_sign_derived_bitcoin_tx(
                &[
                    SpendableBitcoinUtxo {
                        txid: "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20"
                            .to_owned(),
                        vout: 0,
                        value_sat: 80_000,
                    },
                    SpendableBitcoinUtxo {
                        txid: "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
                            .to_owned(),
                        vout: 1,
                        value_sat: 40_000,
                    },
                ],
                "1BoatSLRHtKNngkdXEeobR76b53LETtpyT",
                100_000,
                5_000,
            )
            .unwrap();

        assert!(signed.starts_with("0200000002"));
        assert_eq!(signed.matches("fdffffff").count(), 2);
        assert!(signed.ends_with("00000000"));
    }

    #[test]
    fn bitcoin_p2wpkh_signing_vector_uses_witness_and_rbf() {
        let master = reference_master();
        let recipient = master.derive_bitcoin_segwit_address().unwrap();
        assert!(recipient.starts_with("bc1q"));
        let signed = master
            .build_and_sign_derived_bitcoin_tx_with_options(
                &[SpendableBitcoinUtxo {
                    txid: "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20"
                        .to_owned(),
                    vout: 0,
                    value_sat: 120_000,
                }],
                &recipient,
                100_000,
                5,
                BitcoinAddressType::Segwit,
                0,
            )
            .unwrap();
        assert!(signed.starts_with("020000000001"));
        assert!(signed.contains("fdffffff"));
    }

    #[test]
    fn bitcoin_p2tr_signing_vector_uses_schnorr_key_path() {
        let master = reference_master();
        let recipient = master.derive_bitcoin_taproot_address().unwrap();
        assert!(recipient.starts_with("bc1p"));
        let signed = master
            .build_and_sign_derived_bitcoin_tx_with_options(
                &[SpendableBitcoinUtxo {
                    txid: "202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f"
                        .to_owned(),
                    vout: 0,
                    value_sat: 150_000,
                }],
                &recipient,
                100_000,
                5,
                BitcoinAddressType::Taproot,
                0,
            )
            .unwrap();

        assert_eq!(
            signed,
            "020000000001013f3e3d3c3b3a393837363534333231302f2e2d2c2b2a292827262524232221200000000000fdffffff02a08601000000000022512088c895de9a685f43f58c2f8219bf54c2e1656a21e31c1a8f16ec5c146b1c684a4ec0000000000000225120a8c77b3b26462ace45290eecc283673df8716441ae557d6702e5258ef774ec5c014069d873942c2aa6c4e14a0aa716fb1e5861699b6ea8f1809767fa084d5a4c35b9f0bf62ff9963f1c7c950497fdc9e7bb9fe17fabe7a9b868749e37d4080e7aa2400000000"
        );
        assert!(signed.contains("225120"));
        assert!(signed.contains("0140"));
        assert!(signed.ends_with("00000000"));
    }

    #[test]
    fn litecoin_signing_vector() {
        let master = reference_master();
        let recipient = master.derive_litecoin_address().unwrap();
        let signed = master
            .build_and_sign_derived_litecoin_tx(
                &[
                    SpendableBitcoinUtxo {
                        txid: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                            .to_owned(),
                        vout: 0,
                        value_sat: 90_000,
                    },
                    SpendableBitcoinUtxo {
                        txid: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
                            .to_owned(),
                        vout: 1,
                        value_sat: 30_000,
                    },
                ],
                &recipient,
                100_000,
                4_000,
            )
            .unwrap();

        assert!(signed.starts_with("0200000002"));
        assert_eq!(signed.matches("fdffffff").count(), 2);
        assert!(signed.ends_with("00000000"));
    }

    #[test]
    fn erc20_usdt_signing_vector() {
        let master = reference_master();
        let signed = master
            .sign_derived_erc20_transfer(
                "0xdAC17F958D2ee523a2206206994597C13D831ec7",
                "0x1111111111111111111111111111111111111111",
                1_500_000,
                9,
                25_000_000_000,
                1,
            )
            .unwrap();

        assert_eq!(
            signed,
            "02f8b101098505d21dba008505d21dba0082fde894dac17f958d2ee523a2206206994597c13d831ec780b844a9059cbb0000000000000000000000001111111111111111111111111111111111111111000000000000000000000000000000000000000000000000000000000016e360c001a0e29345ae4903216c3a4fcf8b378941cbcf5f8b167a2391736b4ec888763620a6a00c7910732ad10a68c81d9e92e13ba74533dccad3e093318d059020d2b39ed46c"
        );
    }

    #[test]
    fn erc20_usdc_signing_vector() {
        let master = reference_master();
        let signed = master
            .sign_derived_erc20_transfer(
                "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48",
                "0x2222222222222222222222222222222222222222",
                2_500_000,
                11,
                22_000_000_000,
                1,
            )
            .unwrap();

        assert_eq!(
            signed,
            "02f8b1010b85051f4d5c0085051f4d5c0082fde894a0b86991c6218b36c1d19d4a2e9eb0ce3606eb4880b844a9059cbb000000000000000000000000222222222222222222222222222222222222222200000000000000000000000000000000000000000000000000000000002625a0c080a01f8e3ac5cd56fb7728f6f5d8141386a0c3eddb59c01a71b92f69bb727703c0afa02a8d2be4b485b3fbcf63fcbe46db9b33fedb04fde4bb950fd13f7052d4bf76ba"
        );
    }

    #[test]
    fn solana_transfer_signing_vector() {
        let master = reference_master();
        let signed = master
            .sign_derived_solana_transfer(
                "11111111111111111111111111111112",
                123_456,
                "SysvarC1ock11111111111111111111111111111111",
            )
            .unwrap();

        assert_eq!(
            signed,
            "5D1vz3SnkdSFFqYeBzyjLpQ5fXA1iU6z1vW3vRDqGDptNKoSpNbvqre7rM59HHnLnppAc4mBs3MDedcwFyFoqLyUKM8zhC92EuEbnyrLFWNw5sPkDeheyhR5Qb4MHjyocqBuDrt142VwuQuLduNURbjFL8ynGJ4AJY9A4tTSbFYE6vu4sHLej98AfndSitYFs3H4qBMN4CmeWuLKZ3izhC3MrnewwCDoMykEFAP4d7sC9N85mx3JvmrErtSZyQ79fpPvAzd1b6A9UUxvJaFLukrVpXSavtkxciUXq"
        );
    }

    #[test]
    fn solana_transfer_with_priority_fee_changes_vector() {
        let master = reference_master();
        let plain = master
            .sign_derived_solana_transfer(
                "11111111111111111111111111111112",
                123_456,
                "SysvarC1ock11111111111111111111111111111111",
            )
            .unwrap();
        let priority = master
            .sign_derived_solana_transfer_with_priority_fee(
                "11111111111111111111111111111112",
                123_456,
                "SysvarC1ock11111111111111111111111111111111",
                1_000,
                200_000,
            )
            .unwrap();

        assert_ne!(plain, priority);
        assert!(
            bs58::decode(priority).into_vec().unwrap().len()
                > bs58::decode(plain).into_vec().unwrap().len()
        );
    }

    #[test]
    fn spl_transfer_without_ata_creation_signing_vector() {
        let master = reference_master();
        let signed = master
            .sign_derived_spl_token_transfer(&SplTransferSigningRequest {
                mint_address: "So11111111111111111111111111111111111111112".to_owned(),
                recipient_owner_address: "11111111111111111111111111111112".to_owned(),
                amount: 1_234_567,
                recent_blockhash: "SysvarC1ock11111111111111111111111111111111".to_owned(),
                create_recipient_associated_token_account: false,
                compute_unit_price_microlamports: 1_000,
                compute_unit_limit: 200_000,
            })
            .unwrap();

        assert_eq!(
            signed,
            "4ZVzgX9Y3pHgrMqnytRHFycqauNmzXHnmA6yWfKLkzYyuTLzTHnzTmaYSP1M3Wu11iUMafFSUobRaLo3mzZqm4QE8LYcp5eE32c3z1RfJbR6grT8Hi3Pgwp5HC17859NmgtdE3WzVsRfokz1W7H4TSke22GmPiyjKDjP2ovacae4piqi78VbDhQhg3Vi2vcyDruUUwm9vHH86HPwS6ChnfiJVrWWxdiUt8enieMwmR6taeAwTw8pMwMwPcVQU1vPXd3yjNR4ftCjg8Tc19x5r2bu1CTf17GQCAusWwApGBJ1QbbFLG8NsD9yP5kdvtLUbzB7ybMUSBANVedncBMXJXXsaFJE2TWJQmTNEf9PUZgfuCV7BMZ1esEPo5fq4fdyRuYgxDJ92Ps2DnbJ1f9nX"
        );
    }

    #[test]
    fn spl_transfer_with_ata_creation_signing_vector() {
        let master = reference_master();
        let signed = master
            .sign_derived_spl_token_transfer(&SplTransferSigningRequest {
                mint_address: "So11111111111111111111111111111111111111112".to_owned(),
                recipient_owner_address: "11111111111111111111111111111112".to_owned(),
                amount: 1_234_567,
                recent_blockhash: "SysvarC1ock11111111111111111111111111111111".to_owned(),
                create_recipient_associated_token_account: true,
                compute_unit_price_microlamports: 1_000,
                compute_unit_limit: 200_000,
            })
            .unwrap();

        assert_eq!(
            signed,
            "9o5oxFmfdc3wqdTonoycsrT2Xw4GVuAwfw6PQwb9YpDPzHXY8HqsY5bSEPn13kT8iX96uHq5oXRn8FRtTQbrcuEfCzCApMtgEXk4ZKTw3U3tFpwd4WoCidFw3Lnx2RSfsbDPQf474vyk3McPZSGLnEsCYrDVnmgjFsP3uaeAMKMec1dC5Y7PdZefHxBM9ExdrSDkJtLUyv6sKpAXXZts9SwiCW4stBW7PGzxhjnQ7L6oPaKhAUELXEYkfKRaj3iWdfb4Lu63WMiSgJQSTnQBVgDfnp5KCE5JnXuCassBDGCzaMxd2AyWGHaGVnM3jFp5rpWfK2b5axQA5YQQRHyFqHzdJ3hfHwobe15ge8rwyaVzESAz49apBvXFs9JPM81F9ffaN6S9D45MickNLGASRcprUDZVqLfxRAhgQJ6j4scGpSy6poDWZpbTaaw6G6N9MijBXbTK7UKukYo56m5bagxxLY5ukj54XwonN87neuKoR6Mjcp8EttZzM891e6gEj5LETcZHggtHi1z1ZVTz1RQDxhK3RbqGcKm2f7mdWvxgt9qHNws1Z5FXJn5JXpK7hd84MCd8Tj3uFL9gTfCg9ACvdKp4fZkVJS6NchdougXn7rLYE5JLTEdv7g7YB"
        );
    }

    #[test]
    fn validates_eip55_checksum() {
        assert!(validate_eth_address("0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed").is_ok());
        assert!(validate_eth_address("0x5aaeb6053f3e94c9b9a09f33669435e7ef1beaed").is_ok());
        assert!(validate_eth_address("0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAee").is_err());
        assert!(validate_eth_address("5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed").is_err());
    }

    #[test]
    fn erc20_transfer_request_serializes_expected_selector_and_padded_args() {
        let request = erc20_mainnet_transfer_request(
            1,
            3,
            20_000_000_000,
            "0xdAC17F958D2ee523a2206206994597C13D831ec7".to_owned(),
            "0x1111111111111111111111111111111111111111".to_owned(),
            1_500_000,
        )
        .unwrap();

        assert_eq!(
            hex::encode(request.data),
            "a9059cbb0000000000000000000000001111111111111111111111111111111111111111000000000000000000000000000000000000000000000000000000000016e360"
        );
    }

    #[test]
    fn bitcoin_multi_input_rejects_insufficient_funds_for_fee() {
        let master = reference_master();
        let error = master
            .build_and_sign_derived_bitcoin_tx(
                &[SpendableBitcoinUtxo {
                    txid: "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20"
                        .to_owned(),
                    vout: 0,
                    value_sat: 50_000,
                }],
                "1BoatSLRHtKNngkdXEeobR76b53LETtpyT",
                49_000,
                2_000,
            )
            .unwrap_err();

        assert!(matches!(
            error,
            CryptoError::InsufficientFundsForFee {
                amount_sat: 49_000,
                fee_sat: 2_000,
                available_sat: 50_000
            }
        ));
    }

    #[test]
    fn solana_transfer_rejects_invalid_blockhash() {
        let master = reference_master();
        let error = master
            .sign_derived_solana_transfer(
                "11111111111111111111111111111112",
                1,
                "invalid-blockhash",
            )
            .unwrap_err();

        assert!(matches!(error, CryptoError::InvalidDerivationPath(_)));
    }
}
