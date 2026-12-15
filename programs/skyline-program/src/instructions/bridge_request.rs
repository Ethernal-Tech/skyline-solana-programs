//! Bridge request instruction for creating cross-chain transfer requests.
//!
//! This module contains the logic for creating bridging requests that initiate
//! cross-chain token transfers. Users transfer tokens to the vault (or burn them
//! if the vault is the mint authority) and emit a request event that validators
//! can process to mint/transfer equivalent tokens on the destination chain.

use crate::*;
use anchor_lang::system_program::{transfer, Transfer};
use anchor_spl::{
    associated_token::{create, get_associated_token_address, AssociatedToken, Create},
    token::{self, transfer_checked, Burn, Mint, Token, TokenAccount, TransferChecked},
};

/// Account structure for the bridge_request instruction.
///
/// This struct defines the accounts required to create a bridging request.
/// It includes the user's token account, the vault account, the vault's associated
/// token account (conditionally created), and the token mint for the tokens being bridged.
///
/// `#[event_cpi]` appends the `event_authority` PDA and `program` accounts used by `emit_cpi!`.
#[event_cpi]
#[derive(Accounts)]
pub struct BridgeRequest<'info> {
    /// The user initiating the bridge request
    #[account(mut)]
    pub signer: Signer<'info>,

    /// The validator set account
    #[account(
        mut,
        seeds = [VALIDATOR_SET_SEED],
        bump = validator_set.bump
    )]
    pub validator_set: Account<'info, ValidatorSet>,

    /// The user's associated token account for the tokens being bridged
    #[account(
        mut,
        token::mint = mint,
        token::authority = signer
    )]
    pub signers_ata: Account<'info, TokenAccount>,

    /// The vault account
    #[account(mut, seeds = [VAULT_SEED], bump = vault.bump)]
    pub vault: Account<'info, Vault>,

    /// The vault associated token account for the tokens being bridged.
    /// Only created if transfer branch is taken (not burn).
    /// CHECK: Address is validated via constraint to be the canonical ATA for (vault, mint).
    /// Manual creation is used instead of init_if_needed because the burn branch doesn't
    /// need this account, avoiding unnecessary rent costs.
    #[account(
        mut,
        constraint = vault_ata.key() == get_associated_token_address(
            &vault.key(),
            &mint.key()
        ) @ CustomError::InvalidVault
    )]
    pub vault_ata: UncheckedAccount<'info>,

    /// The token mint for the tokens being bridged
    #[account(mut)]
    pub mint: Account<'info, Mint>,

    /// The TokenRegistry PDA for this token id.
    ///
    /// Determines the bridge mechanic for this token:
    ///   - is_lock_unlock = true  → transfer tokens into vault (lock)
    ///   - is_lock_unlock = false → burn tokens from user's account
    ///
    /// Only tokens registered via register_lock_unlock_token or register_mint_burn_token
    /// are permitted to be bridged. The account address is derived from the
    /// stored token_id, and the stored mint must match `mint`.
    #[account(
        seeds = [TOKEN_REGISTRY_SEED, token_registry.token_id.to_le_bytes().as_ref()],
        bump = token_registry.bump,
        constraint = token_registry.mint == mint.key() @ CustomError::TokenNotRegistered,
    )]
    pub token_registry: Account<'info, TokenRegistry>,

    /// The token program for token operations (burn/transfer)
    pub token_program: Program<'info, Token>,

    /// The system program for account creation
    pub system_program: Program<'info, System>,

    /// The associated token program for creating token accounts
    pub associated_token_program: Program<'info, AssociatedToken>,

    /// Fee configuration PDA — read to get fee amounts & treasury
    #[account(
        seeds = [FEE_CONFIG_SEED],
        bump = fee_config.bump
    )]
    pub fee_config: Account<'info, FeeConfig>,

    /// Treasury — receives operational fee immediately
    /// CHECK: Validated against fee_config.treasury
    #[account(
        mut,
        constraint = treasury.key() == fee_config.treasury @ CustomError::InvalidTreasury
    )]
    pub treasury: UncheckedAccount<'info>,

    /// Instructions sysvar, read to reject other instructions of this program in the transaction.
    /// CHECK: Address-constrained to the instructions sysvar.
    #[account(address = anchor_lang::solana_program::sysvar::instructions::ID)]
    pub instructions: UncheckedAccount<'info>,
}

impl<'info> BridgeRequest<'info> {
    /// Process the bridge_request instruction.
    ///
    /// This function validates the user has sufficient tokens, then either burns them
    /// (if the vault is the mint authority) or transfers them to the vault's associated
    /// token account. It then emits a bridge request event that validators can process
    /// to mint/transfer equivalent tokens on the destination chain.
    ///
    /// # Arguments
    /// * `ctx` - The instruction context containing all required accounts
    /// * `amount` - The amount of tokens to bridge to the destination chain
    /// * `receiver` - The receiver's address on the destination chain (variable length byte vector)
    /// * `destination_chain` - The chain ID of the destination blockchain
    ///
    /// # Returns
    /// * `Result<()>` - Returns Ok(()) on success or an error on failure
    ///
    /// # Errors
    /// * `InvalidAmount` - If amount is zero
    /// * `InsufficientFunds` - If the user doesn't have enough tokens to bridge
    /// * `InvalidVault` - If vault_ata address doesn't match the canonical ATA for (vault, mint)
    /// * `MultipleProgramInstructions` - If another instruction of this program is in the transaction
    /// * `CpiNotAllowed` - If this instruction is called through CPI
    ///
    /// # Process Flow
    /// 1. Validates that the amount is greater than zero
    /// 2. Validates that the user has sufficient token balance
    /// 3. If vault is mint authority: burns tokens from user's account
    /// 4. If vault is not mint authority:
    ///    a. Creates vault's ATA if it doesn't exist (manual creation)
    ///    b. Transfers tokens to vault's ATA
    /// 5. Emits a bridge request event with transfer details
    /// 6. Increments the bridge request count
    pub fn process_instruction(
        ctx: Context<BridgeRequest>,
        amount: u64,
        receiver: String,
        destination_chain: String,
        fee: u64,
    ) -> Result<()> {
        require_single_program_instruction(&ctx.accounts.instructions.to_account_info())?;

        let mint = &ctx.accounts.mint;
        let from = &ctx.accounts.signers_ata;
        let signer = &ctx.accounts.signer;
        let token_program = &ctx.accounts.token_program;
        let vault = &ctx.accounts.vault;
        let vault_ata = &ctx.accounts.vault_ata;
        let validator_set = &mut ctx.accounts.validator_set;
        let fee_config = &ctx.accounts.fee_config;
        let token_registry = &ctx.accounts.token_registry;

        // Validate amount is greater than minimum bridging amount
        require!(
            amount >= token_registry.min_bridging_amount,
            CustomError::BridgingAmountTooLow
        );

        // Validate that the user has sufficient tokens to bridge
        require!(from.amount >= amount, CustomError::InsufficientFunds);

        // safe to add here because we validate in initialize/update_fee_config that these two values together never overflow u64
        let required_fee = fee_config.min_operational_fee + fee_config.bridge_fee;

        require!(fee >= required_fee, CustomError::InsufficientFee);
        // Split:
        // bridge_fee → vault PDA (held in escrow; paid out to relayer in bridge_transaction)
        // op_fee     → treasury (min_op_fee + any user surplus tip)
        let bridge_fee = fee_config.bridge_fee;
        // safe to subtract here because we validated above that fee >= required_fee, which includes bridge_fee
        let op_fee = fee - bridge_fee;

        // bridge_fee → vault PDA (SOL escrow)
        //
        // Vault is a program-owned PDA, but `from` is the system-owned signer,
        // so the system_program::transfer CPI is valid here. The lamports
        // accumulate on the vault PDA and are later disbursed to the relayer
        // during bridge_transaction.
        transfer(
            CpiContext::new(
                ctx.accounts.system_program.to_account_info(),
                Transfer {
                    from: signer.to_account_info(),
                    to: vault.to_account_info(),
                },
            ),
            bridge_fee,
        )?;

        // op_fee → treasury (SOL)
        transfer(
            CpiContext::new(
                ctx.accounts.system_program.to_account_info(),
                Transfer {
                    from: signer.to_account_info(),
                    to: ctx.accounts.treasury.to_account_info(),
                },
            ),
            op_fee,
        )?;

        // Determine whether to burn or transfer based on the token's registry type.
        if !token_registry.is_lock_unlock {
            // Burn branch: vault is mint authority
            // Tokens are burned from user's account, no vault ATA needed
            let cpi_accounts = Burn {
                mint: mint.to_account_info(),
                from: from.to_account_info(),
                authority: signer.to_account_info(),
            };

            let cpi_context = CpiContext::new(token_program.to_account_info(), cpi_accounts);
            token::burn(cpi_context, amount)?;
        } else {
            // Transfer branch: vault is not mint authority
            // Create vault ATA if it doesn't exist, then transfer tokens
            // Manual creation is necessary because:
            // 1. The burn branch doesn't need vault_ata (would waste rent with init_if_needed)
            // 2. We only create the account when we actually need it
            if vault_ata.data_is_empty() {
                create(CpiContext::new(
                    ctx.accounts.associated_token_program.to_account_info(),
                    Create {
                        payer: signer.to_account_info(),
                        associated_token: vault_ata.to_account_info(),
                        authority: vault.to_account_info(),
                        mint: mint.to_account_info(),
                        system_program: ctx.accounts.system_program.to_account_info(),
                        token_program: token_program.to_account_info(),
                    },
                ))?;
            }

            // Transfer tokens from user to vault
            let cpi_accounts = TransferChecked {
                from: from.to_account_info(),
                to: vault_ata.to_account_info(),
                authority: signer.to_account_info(),
                mint: mint.to_account_info(),
            };

            let cpi_context = CpiContext::new(token_program.to_account_info(), cpi_accounts);
            transfer_checked(cpi_context, amount, mint.decimals)?;
        }

        // Emit bridge request event for validators to process. emit_cpi! records it as a self-CPI
        // signed by the event_authority PDA, so it is not subject to log truncation and cannot be
        // forged by another program in the same transaction.
        emit_cpi!(BridgeRequestEvent {
            sender: signer.key(),
            amount,
            receiver,
            destination_chain,
            mint_token: mint.key(),
            bridge_fee,
            operation_fee: op_fee,
            value: bridge_fee,
        });

        // Increment the bridge request count
        validator_set.bridge_request_count += 1;

        Ok(())
    }
}
