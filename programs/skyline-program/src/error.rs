//! Custom error types for the Skyline bridge program.
//!
//! This module defines all the custom error conditions that can occur during
//! bridge operations. These errors provide clear feedback about what went wrong
//! and help with debugging and user experience.

use anchor_lang::prelude::*;

/// Custom error codes for the Skyline bridge program.
///
/// Each error variant represents a specific failure condition that can occur
/// during bridge operations. The error messages are designed to be clear and
/// actionable for developers and users.
#[error_code]
pub enum CustomError {
    /// Maximum number of validators exceeded.
    ///
    /// This error occurs when trying to set more than 128 validators in the validator set.
    /// The limit is defined by the `MAX_VALIDATORS` constant.
    #[msg("Maximum number of validators exceeded")]
    MaxValidatorsExceeded,

    /// Minimum number of validators not met.
    ///
    /// This error occurs when trying to set fewer than 4 validators in the validator set.
    /// A minimum number of validators is required for proper decentralization and security.
    #[msg("Minimum number of validators not met")]
    MinValidatorsNotMet,

    /// Validators need to be unique.
    ///
    /// This error occurs when duplicate validator public keys are provided during
    /// validator set initialization or updates. Each validator must have a unique identity.
    #[msg("Validators need to be unique")]
    ValidatorsNotUnique,

    /// Not enough signers provided.
    ///
    /// This error occurs when the number of validator signatures provided is less than
    /// the required consensus threshold. The threshold is automatically calculated using
    /// the formula: num_signers - floor((num_signers - 1) / 3).
    #[msg("Not enough signers provided")]
    NotEnoughSigners,

    /// Invalid signer provided.
    ///
    /// This error occurs when a signer is not part of the current validator set.
    /// Only validators from the authorized set can sign critical bridge operations.
    #[msg("Invalid signer provided")]
    InvalidSigner,

    /// Insufficient funds in the account.
    ///
    /// This error occurs when a user tries to bridge more tokens than they have
    /// available in their token account. The user must have sufficient balance
    /// to cover the bridging amount.
    #[msg("Insufficient funds in the account")]
    InsufficientFunds,

    /// Invalid batch ID provided.
    ///
    /// This error occurs when the batch_id is not greater than the last_batch_id.
    /// Batch IDs must be strictly increasing to prevent replay attacks and ensure
    /// sequential processing of operations.
    #[msg("Invalid batch id; Batch Id must be higher than last batch id")]
    InvalidBatchId,

    /// Invalid receiver provided.
    ///
    /// This error occurs when a receiver is the same as the payer.
    #[msg("Invalid receiver provided")]
    InvalidReceiver,

    /// Invalid mint token provided.
    ///
    /// This error occurs when a mint token is the same as the payer's mint token.
    #[msg("Invalid mint token provided")]
    InvalidMintToken,

    /// No signers provided.
    ///
    /// This error occurs when no signers are provided.
    #[msg("No signers provided")]
    NoSignersProvided,

    /// Adding existing signer.
    ///
    /// This error occurs when a signer is already in the validator set.
    #[msg("Adding existing signer")]
    AddingExistingSigner,

    /// Removing non existent signer.
    ///
    /// This error occurs when a signer is not in the validator set.
    #[msg("Removing non existent signer")]
    RemovingNonExistentSigner,

    /// Duplicate signers provided.
    ///
    /// This error occurs when duplicate signers are provided.
    #[msg("Duplicate signers provided")]
    DuplicateSignersProvided,

    /// Invalid vault provided.
    ///
    /// This error occurs when the vault is not valid.
    #[msg("Invalid vault provided")]
    InvalidVault,

    /// Invalid amount provided.
    ///
    /// This error occurs when the amount is zero.
    #[msg("Amount must be greater than zero")]
    InvalidAmount,
    /// Invalid token account.
    ///
    /// This error occurs when the token account is not valid.
    #[msg("Invalid token account")]
    InvalidTokenAccount,

    /// Duplicate validators found in added list.
    ///
    /// This error occurs when there are duplicate validators in the added list during a validator set update.
    #[msg("Duplicate validators found in added list")]
    DuplicateValidatorsInAdded,

    /// Duplicate validators found in removed list.
    ///
    /// This error occurs when there are duplicate validators in the removed list during a validator set update.
    #[msg("Duplicate validators found in removed list")]
    DuplicateValidatorsInRemoved,

    #[msg("Validator key cannot be default pubkey")]
    InvalidValidatorKey,

    #[msg("Too many validators changed in a single update")]
    MaxValidatorsChangeExceeded,

    /// Cannot add and remove the same signer.
    ///     
    /// This error occurs when the same validator is present in both the added and removed lists during a validator set update.
    #[msg("Cannot add and remove the same signer")]
    AddingAndRemovingSameSigner,

    /// Cannot remove more validators than will exist after additions.
    ///
    /// This error occurs when the number of validators being removed exceeds the number of validators that will remain after additions during a validator set update.
    #[msg("Cannot remove more validators than will exist after additions")]
    TooManyValidatorsRemoved,

    #[msg("Insufficient bridge fee provided")]
    InsufficientFee,

    #[msg("Treasury account does not match fee config")]
    InvalidTreasury,

    #[msg("Unauthorized action attempted")]
    Unauthorized,

    #[msg("Fee values overflow when combined — reduce min_operational_fee or bridge_fee")]
    FeeConfigOverflow,

    #[msg("Bridging amount is below the minimum threshold")]
    BridgingAmountTooLow,

    /// Fired when TokenRegistry PDA already exists for the given token_id.
    /// Gateway parity: TokenIdAlreadyRegistered(_tokenId) revert.
    /// Two mints sharing a token_id would break destination-chain routing.
    #[msg("Token ID is already registered to another mint")]
    TokenIdAlreadyRegistered,

    /// Fired when bridge_request is called with a mint that has no
    /// TokenRegistry PDA. Only whitelisted mints can be bridged.
    #[msg("Mint is not registered in the token registry")]
    TokenNotRegistered,

    /// Fired when an instruction expects is_lock_unlock = true
    /// but the TokenRegistry says false.
    /// Guards against e.g. trying to do a vault transfer on a MintBurn token.
    #[msg("Token is not a Lock/Unlock token")]
    NotLockUnlock,

    /// Fired when an instruction expects is_lock_unlock = false
    /// but the TokenRegistry says true.
    /// Guards against e.g. trying to burn a LockUnlock token.
    #[msg("Token is not a Mint/Burn token")]
    NotMintBurn,

    #[msg("Not enough validators signed this transaction")]
    InsufficientSigners,

    #[msg("Mint list is empty or inconsistent with transfers.")]
    InvalidMintList,

    #[msg("remaining_accounts layout is inconsistent with instruction arguments.")]
    InvalidRemainingAccounts,

    #[msg("A required account was not found in the transaction account list.")]
    AccountNotFound,

    #[msg("Transfer count must be greater or equal than 1.")]
    InvalidTransferCount,

    #[msg("Program version string from build exceeds max storage length")]
    VersionStringTooLong,

    /// Fired when a native-SOL transfer in `bridge_transaction` would drop the
    /// vault PDA below its rent-exempt minimum, or simply requests more
    /// lamports than the vault holds.
    #[msg("Vault has insufficient lamports to fulfil the native SOL transfer")]
    InsufficientVaultLamports,

    /// Fired when the ed25519 signed payload cannot be decoded or does not match
    /// the bridge_transaction instruction arguments.
    #[msg("Validator-signed payload is invalid or inconsistent with the instruction")]
    InvalidSignedPayload,

    #[msg("New authority must sign, be non-default, and differ from the current authority")]
    InvalidNewAuthority,

    /// Fired when another top-level instruction in the same transaction calls this program.
    /// The oracle keys events by transaction signature, so only one event-emitting
    /// instruction is allowed per transaction.
    #[msg("Only one instruction of this program is allowed per transaction")]
    MultipleProgramInstructions,

    /// Fired when an event-emitting instruction is called through CPI from another program.
    /// Another program could call this program several times in one top-level instruction,
    /// which would put several events under one transaction signature.
    #[msg("This instruction must be called directly by the transaction, not through CPI")]
    CpiNotAllowed,

    /// Fired when `bridge_transaction` runs after the signed `expiry_slot`. The oracles may
    /// already have declared the batch failed and paid its transactions through another batch.
    #[msg("Batch expired: the current slot is past the signed expiry slot")]
    BatchExpired,
}
