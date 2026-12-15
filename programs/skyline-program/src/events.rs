//! Event definitions for the Skyline bridge program.
//!
//! This module defines all the events that are emitted by the bridge program.
//! Events are used to notify off-chain systems about important state changes
//! and can be indexed by blockchain explorers and monitoring systems.

use anchor_lang::prelude::*;

/// Event emitted when a bridging transaction is successfully executed.
///
/// This event is emitted after a bridging transaction has received sufficient
/// validator approvals and the tokens have been transferred or minted to the recipient.
#[event]
pub struct TransactionExecutedEvent {
    /// The batch ID of the executed transaction
    pub batch_id: u64,

    /// The number of transfers in the executed transaction
    pub transfer_count: u8,

    /// Lamports paid from the vault PDA to the relayer (`payer`) as
    /// compensation for submitting this batch. `0` when the relayer chose
    /// not to take a fee (e.g. subsidized batches).
    pub fee: u64,
}

/// Event emitted when a validator-signed batch arrives after its signed `expiry_slot`.
///
/// The batch pays nothing; its `batch_id` is used up so the batch can never run again, like a
/// batch past its TTL on the EVM gateway.
#[event]
pub struct BatchExpiredEvent {
    /// The batch ID of the expired batch
    pub batch_id: u64,
}

/// Event emitted when the validator set is successfully updated.
///
/// This event is emitted after a validator set change proposal has received
/// sufficient validator approvals and the changes have been applied to the validator set.
#[event]
pub struct ValidatorSetUpdatedEvent {
    /// The new list of validator signers after the update
    pub new_signers: Vec<Pubkey>,
    /// The new consensus threshold for the validator set
    pub new_threshold: u8,
    /// The batch ID associated with the validator set update
    pub batch_id: u64,
}

/// Event emitted when a bridge request is created.
///
/// This event is emitted when a user initiates a cross-chain token transfer.
/// The event contains all the information needed for validators to process
/// the request and execute the corresponding transaction on the destination chain.
#[event]
pub struct BridgeRequestEvent {
    /// Public key of the user who initiated the bridge request
    pub sender: Pubkey,
    /// Amount of tokens to be bridged to the destination chain
    pub amount: u64,
    /// The recipient's address on the destination chain, encoded as a string.
    pub receiver: String,
    /// Identifier for the destination blockchain (e.g., "ethereum", "bsc", "polygon")
    pub destination_chain: String,
    /// Public key of the token mint being bridged
    pub mint_token: Pubkey,
    /// The fee amount for the relayer to process this bridge request
    pub bridge_fee: u64,
    /// The operation fee for the bridge to maintain its operations
    pub operation_fee: u64,
    /// Transaction value (bridge_fee + amount if currency is bridged)
    pub value: u64,
}

/// Emitted when the authority updates `ProgramConfig.version_string` after deploy.
#[event]
pub struct ProgramVersionUpdatedEvent {
    /// Semver string (max 32 bytes on-chain).
    pub version_string: String,
}

/// Emitted when the bridge admin is rotated by `set_authority`.
#[event]
pub struct AuthorityChangedEvent {
    /// Authority that signed the rotation.
    pub old_authority: Pubkey,
    /// Authority now stored on `FeeConfig` and `ProgramConfig`.
    pub new_authority: Pubkey,
}

/// Emitted when fee config values are updated by the authority.
#[event]
pub struct FeeConfigUpdatedEvent {
    /// Minimum operational fee (SOL lamports)
    pub min_operational_fee: u64,

    /// Bridge fee paid to relayer (SOL lamports)
    pub bridge_fee: u64,

    /// Treasury address
    pub treasury: Pubkey,
}

/// Emitted when a LockUnlock token is registered.
/// Gateway parity: TokenRegistered event in Gateway.sol
///
/// LockUnlock path:
///   mint pre-exists (e.g. USDC, WSOL)
///   vault ATA receives/releases tokens
///   no new SPL mint is created
///   is_lock_unlock always true
#[event]
pub struct LockUnlockTokenRegisteredEvent {
    /// Gateway-compatible uint16 identifier.
    /// Destination chain uses this to route events.
    pub token_id: u16,

    /// The pre-existing SPL mint being registered.
    pub mint: Pubkey,

    /// Minimum raw token amount allowed per bridge_request.
    /// Token-decimal-aware: e.g. for USDC this would be 1_000_000 (1 USDC with 6 decimals).
    pub min_bridging_amount: u64,
}

/// Emitted when tokens are deposited (locked) into the bridge vault via
/// the `hot_wallet_increment` instruction.
///
/// Off-chain systems use this to track top-ups of vault liquidity for
/// lock/unlock bridgeable tokens.
#[event]
pub struct HotWalletIncrementEvent {
    /// The depositor's wallet pubkey.
    pub sender: Pubkey,

    /// The mint of the tokens that were locked into the vault.
    pub mint: Pubkey,

    /// The amount of tokens locked, in the mint's native base units.
    pub amount: u64,
}

/// Emitted when the authority updates `TokenRegistry.min_bridging_amount`.
#[event]
pub struct MinBridgingAmountUpdatedEvent {
    /// Gateway-compatible uint16 identifier.
    pub token_id: u16,

    /// The SPL mint for this registry entry.
    pub mint: Pubkey,

    /// Updated minimum raw token amount allowed per bridge_request.
    pub min_bridging_amount: u64,
}

/// Emitted when a MintBurn token is registered.
/// Gateway parity: TokenRegistered event in Gateway.sol
///
/// MintBurn path:
///   new SPL mint CREATED during this instruction
///   vault PDA is set as mint_authority
///   tokens burned on bridge_request
///   tokens minted on bridge_transaction
///   is_lock_unlock always false
#[event]
pub struct MintBurnTokenRegisteredEvent {
    /// Gateway-compatible uint16 identifier.
    pub token_id: u16,

    /// The NEWLY CREATED SPL mint.
    /// Client generated the keypair — this is its public key.
    pub mint: Pubkey,

    /// On-chain token name stored in Metaplex metadata.
    pub name: String,

    /// On-chain token symbol stored in Metaplex metadata.
    pub symbol: String,
}
