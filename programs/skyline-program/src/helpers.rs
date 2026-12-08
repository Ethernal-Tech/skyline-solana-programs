//! Helper functions for the Skyline bridge program.
//!
//! This module contains utility functions used throughout the bridge program
//! for common operations like threshold calculation and authority validation.

use anchor_lang::prelude::*;
use anchor_lang::solana_program::instruction::{get_stack_height, TRANSACTION_LEVEL_STACK_HEIGHT};
use anchor_lang::solana_program::sysvar::instructions::{
    load_current_index_checked, load_instruction_at_checked,
};

use crate::CustomError;

/// Calculates the consensus threshold for a given number of validators.
///
/// Formula: `num_signers - floor((num_signers - 1) / 3)`
///
/// This ensures Byzantine Fault Tolerance: the system can tolerate up to
/// `floor((num_signers - 1) / 3)` Byzantine (malicious or offline) validators
/// while still reaching consensus.
///
/// # Arguments
///
/// * `num_signers` - The number of validators in the validator set
///
/// # Returns
///
/// The minimum number of validator signatures required for consensus
///
/// # Examples
///
/// ```
/// // 4 validators: 4 - 1 = 3 (75%) - tolerates 1 Byzantine
/// // 5 validators: 5 - 1 = 4 (80%) - tolerates 1 Byzantine
/// // 7 validators: 7 - 2 = 5 (71%) - tolerates 2 Byzantine
/// // 10 validators: 10 - 3 = 7 (70%) - tolerates 3 Byzantine
/// ```
pub fn calculate_threshold(num_signers: usize) -> u8 {
    // Integer division automatically floors in Rust
    num_signers as u8 - ((num_signers - 1) / 3) as u8
}

/// Rejects the transaction unless the current instruction is the only call to this program in it.
///
/// Every event-emitting instruction (`bridge_request`, `bridge_transaction`,
/// `hot_wallet_increment`) calls this first. The oracle keys what it stores by the transaction
/// signature, so two of these events in one transaction would overwrite each other off-chain.
/// The current instruction must be top-level, not a CPI from another program (which could call
/// this program several times), and no other top-level instruction may call this program. Together
/// this keeps it to one event per signature.
///
/// # Errors
/// * `CpiNotAllowed`               - The current instruction is called through CPI
/// * `InvalidRemainingAccounts`    - The instructions sysvar cannot be read
/// * `MultipleProgramInstructions` - Another top-level instruction calls this program
pub fn require_single_program_instruction(instructions_sysvar: &AccountInfo) -> Result<()> {
    require_eq!(
        get_stack_height(),
        TRANSACTION_LEVEL_STACK_HEIGHT,
        CustomError::CpiNotAllowed
    );

    // Also checks that the account is the instructions sysvar.
    let current_ix_idx = load_current_index_checked(instructions_sysvar)
        .map_err(|_| error!(CustomError::InvalidRemainingAccounts))?;

    // The sysvar data starts with the number of top-level instructions as a u16 LE.
    let ix_count = {
        let data = instructions_sysvar.try_borrow_data()?;
        require!(data.len() >= 2, CustomError::InvalidRemainingAccounts);
        u16::from_le_bytes([data[0], data[1]])
    };

    for idx in 0..ix_count {
        if idx == current_ix_idx {
            continue;
        }

        let ix = load_instruction_at_checked(idx as usize, instructions_sysvar)
            .map_err(|_| error!(CustomError::InvalidRemainingAccounts))?;

        require!(
            ix.program_id != crate::ID,
            CustomError::MultipleProgramInstructions
        );
    }

    Ok(())
}
