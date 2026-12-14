import * as anchor from "@coral-xyz/anchor";
import { Program, web3 } from "@coral-xyz/anchor";
import { SkylineProgram } from "../target/types/skyline_program";
import { expect } from "chai";
import { BN } from "bn.js";
import nacl from "tweetnacl";
import {
  ASSOCIATED_TOKEN_PROGRAM_ID,
  getAccount,
  getAssociatedTokenAddressSync,
  TOKEN_PROGRAM_ID
} from "@solana/spl-token";
import {
  SkylineTestFixture,
  TestContext,
  airdrop,
  generateValidators
} from "./fixtures";

type TransferItem = {
  recipient: web3.PublicKey;
  mintIndex: number;
  amount: BN;
};

function u16(n: number): Buffer {
  const b = Buffer.alloc(2);
  b.writeUInt16LE(n, 0);
  return b;
}

/** gagliardetto/binary slice length: uvarint. */
function uvarint(n: number): Buffer {
  const out: number[] = [];
  let v = n;
  while (v >= 0x80) {
    out.push((v & 0x7f) | 0x80);
    v >>>= 7;
  }
  out.push(v);
  return Buffer.from(out);
}

function u64LE(n: bigint): Buffer {
  const b = Buffer.alloc(8);
  b.writeBigUInt64LE(n, 0);
  return b;
}

type SolanaPayloadInput = {
  blockhash: Uint8Array;
  receivers: { address: Uint8Array; tokenId: number; amount: bigint }[];
  feeAmount: bigint;
  batchId: bigint;
  expirySlot: bigint;
};

function encodeSolanaPayload(payload: SolanaPayloadInput): Buffer {
  const receiverParts: Buffer[] = [];
  for (const r of payload.receivers) {
    receiverParts.push(Buffer.from(r.address), u16(r.tokenId), u64LE(r.amount));
  }
  return Buffer.concat([
    Buffer.from(payload.blockhash),
    uvarint(payload.receivers.length),
    ...receiverParts,
    u64LE(payload.feeAmount),
    u64LE(payload.batchId),
    u64LE(payload.expirySlot)
  ]);
}

function buildEd25519BatchIx(signers: web3.Keypair[], message: Buffer) {
  const count = signers.length;
  const headerSize = 2 + count * 14;
  const chunks: Buffer[] = [];
  const offsets: Buffer[] = [];
  const perSignerPayloadSize = 64 + 32; // signature + pubkey
  const sharedMessageOffset = headerSize + count * perSignerPayloadSize;
  let cursor = headerSize;

  for (const kp of signers) {
    const sig = Buffer.from(nacl.sign.detached(message, kp.secretKey));
    const pk = Buffer.from(kp.publicKey.toBytes());

    const sigOffset = cursor;
    cursor += sig.length;
    const pkOffset = cursor;
    cursor += pk.length;

    offsets.push(
      Buffer.concat([
        u16(sigOffset),
        u16(0xffff),
        u16(pkOffset),
        u16(0xffff),
        u16(sharedMessageOffset),
        u16(message.length),
        u16(0xffff)
      ])
    );
    chunks.push(sig, pk);
  }
  chunks.push(Buffer.from(message));

  const data = Buffer.concat([
    Buffer.from([count, 0]),
    Buffer.concat(offsets),
    Buffer.concat(chunks)
  ]);

  return new web3.TransactionInstruction({
    programId: new web3.PublicKey("Ed25519SigVerify111111111111111111111111111"),
    keys: [],
    data
  });
}

function buildEd25519BatchIxWithOneInvalid(
  signers: web3.Keypair[],
  message: Buffer,
  invalidIndex: number
) {
  const ix = buildEd25519BatchIx(signers, message);
  const data = Buffer.from(ix.data);
  const descriptorStart = 2 + invalidIndex * 14;
  const sigOffset = data.readUInt16LE(descriptorStart);
  data[sigOffset] ^= 0xff;
  return new web3.TransactionInstruction({
    programId: ix.programId,
    keys: ix.keys,
    data
  });
}

describe("bridge-transaction ed25519 flow", () => {
  anchor.setProvider(anchor.AnchorProvider.env());
  const provider = anchor.getProvider() as anchor.AnchorProvider;
  const program = anchor.workspace.skylineProgram as Program<SkylineProgram>;
  const owner = provider.wallet as anchor.Wallet;

  const ctx: TestContext = {
    provider,
    program,
    owner,
    connection: provider.connection
  };
  const fixture = new SkylineTestFixture(ctx);

  const recipient = web3.Keypair.generate().publicKey;
  let mint: web3.PublicKey;
  let vaultPDA: web3.PublicKey;
  let threshold = 0;
  let validatorSigners: web3.Keypair[] = [];
  let outsideSigner: web3.Keypair;

  const makeSignedPayload = (
    batchId: BN,
    transfers: TransferItem[],
    tokenIds: number[],
    feeAmount = 0n,
    expirySlot = 0xffffffffffffffffn
  ) =>
    encodeSolanaPayload({
      blockhash: Buffer.alloc(32, 7),
      receivers: transfers.map((t) => ({
        address: t.recipient.toBytes(),
        tokenId: tokenIds[t.mintIndex],
        amount: BigInt(t.amount.toString())
      })),
      feeAmount,
      batchId: BigInt(batchId.toString()),
      expirySlot
    });

  const buildRemainingAccounts = (
    transfers: TransferItem[],
    mints: web3.PublicKey[],
    tokenIds: number[]
  ) => {
    const mintMetas = mints.map((m) => ({
      pubkey: m,
      isSigner: false,
      isWritable: true
    }));
    const walletMetas = transfers.map((t) => ({
      pubkey: t.recipient,
      isSigner: false,
      isWritable: false
    }));
    const registryMetas = tokenIds.map((tokenId) => ({
      pubkey: fixture.pdas.tokenRegistry(tokenId),
      isSigner: false,
      isWritable: false
    }));
    const recipientAtaMetas = transfers.map((t) => ({
      pubkey: getAssociatedTokenAddressSync(mints[t.mintIndex], t.recipient),
      isSigner: false,
      isWritable: true
    }));
    const vaultAtaMetas = mints.map((m) => ({
      pubkey: getAssociatedTokenAddressSync(m, vaultPDA, true),
      isSigner: false,
      isWritable: true
    }));
    return [
      ...mintMetas,
      ...walletMetas,
      ...registryMetas,
      ...recipientAtaMetas,
      ...vaultAtaMetas
    ];
  };

  const buildBridgeIx = async (
    transfers: TransferItem[],
    mints: web3.PublicKey[],
    batchId: BN
  ) => {
    return await program.methods
      .bridgeTransaction()
      .accountsPartial({
        payer: owner.publicKey,
        validatorSet: fixture.pdas.validatorSet(),
        vault: fixture.pdas.vault(),
        tokenProgram: TOKEN_PROGRAM_ID,
        systemProgram: web3.SystemProgram.programId,
        associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
        instructions: web3.SYSVAR_INSTRUCTIONS_PUBKEY
      })
      .remainingAccounts(buildRemainingAccounts(transfers, mints, [177]))
      .instruction();
  };

  const sendTx = async (instructions: web3.TransactionInstruction[]) => {
    const tx = new web3.Transaction();
    instructions.forEach((ix) => tx.add(ix));
    return await provider.sendAndConfirm(tx, []);
  };

  const assertTxError = (
    e: any,
    expectedCode: string,
    expectedLogFragment: string
  ) => {
    const code = e?.error?.errorCode?.code ?? e?.errorCode?.code;
    if (code) {
      expect(code).to.equal(expectedCode);
      return;
    }

    const logs = (e?.logs ?? e?.error?.logs ?? []).join("\n");
    const msg = e?.message ?? "";
    const combined = `${msg}\n${logs}`;
    expect(combined).to.include(expectedLogFragment);
  };

  before("load validator keys and setup mint", async function () {
    const isInitialized = await fixture.isInitialized();
    if (!isInitialized) {
      const initValidators = generateValidators(5).map((v) => v.publicKey);
      const treasury = web3.Keypair.generate();
      const relayer = web3.Keypair.generate();
      await airdrop(provider.connection, treasury.publicKey, web3.LAMPORTS_PER_SOL);
      await fixture.initialize.call(initValidators, 0, {
        minOperationalFee: 1_000,
        bridgeFee: 500,
        treasury: treasury.publicKey,
        relayer: relayer.publicKey
      });
    }

    const vs = await fixture.accounts.getValidatorSet(fixture.pdas.validatorSet());
    threshold = vs.threshold;
    vaultPDA = fixture.pdas.vault();

    const pool = generateValidators(200);
    const byPk = new Map(pool.map((kp) => [kp.publicKey.toBase58(), kp]));
    validatorSigners = vs.signers.map((pk) => byPk.get(pk.toBase58())!).filter(Boolean);

    if (validatorSigners.length !== vs.signers.length) {
      this.skip();
      return;
    }

    outsideSigner = generateValidators(201)[200];
    mint = await fixture.mints.create(owner.publicKey, 9);
    await fixture.tokenRegistry.registerLockUnlock({
      mint,
      tokenId: 177,
      minBridgingAmount: 1
    });
    await fixture.mints.mintTo(mint, vaultPDA, 1_000_000_000, true);
  });

  it("fails when ed25519 validation ix is missing", async () => {
    const batchId = new BN(await fixture.nextBatchId());
    const transfers: TransferItem[] = [{ recipient, mintIndex: 0, amount: new BN(1000) }];
    const bridgeIx = await buildBridgeIx(transfers, [mint], batchId);

    let threw = false;
    try {
      await sendTx([bridgeIx]);
    } catch (e: any) {
      threw = true;
      assertTxError(
        e,
        "InvalidRemainingAccounts",
        "remaining_accounts layout is inconsistent"
      );
    }
    expect(threw).to.equal(true);
  });

  it("fails when ed25519 signature is invalid", async () => {
    const batchId = new BN(await fixture.nextBatchId());
    const transfers: TransferItem[] = [{ recipient, mintIndex: 0, amount: new BN(1000) }];
    const msg = makeSignedPayload(batchId, transfers, [177]);
    const signers = validatorSigners.slice(0, threshold);
    const edIx = buildEd25519BatchIxWithOneInvalid(signers, msg, 0);
    const bridgeIx = await buildBridgeIx(transfers, [mint], batchId);

    let threw = false;
    try {
      await sendTx([bridgeIx, edIx]);
    } catch {
      threw = true;
    }
    expect(threw).to.equal(true);
  });

  it("fails when batch contains one valid and one invalid signature", async () => {
    const batchId = new BN(await fixture.nextBatchId());
    const transfers: TransferItem[] = [{ recipient, mintIndex: 0, amount: new BN(1000) }];
    const msg = makeSignedPayload(batchId, transfers, [177]);
    const two = validatorSigners.slice(0, 2);
    const edIx = buildEd25519BatchIxWithOneInvalid(two, msg, 1);
    const bridgeIx = await buildBridgeIx(transfers, [mint], batchId);

    let threw = false;
    try {
      await sendTx([bridgeIx, edIx]);
    } catch {
      threw = true;
    }
    expect(threw).to.equal(true);
  });

  it("fails when one signer is not in validator set", async () => {
    const batchId = new BN(await fixture.nextBatchId());
    const transfers: TransferItem[] = [{ recipient, mintIndex: 0, amount: new BN(1000) }];
    const msg = makeSignedPayload(batchId, transfers, [177]);
    const signers = [...validatorSigners.slice(0, threshold - 1), outsideSigner];
    const edIx = buildEd25519BatchIx(signers, msg);
    const bridgeIx = await buildBridgeIx(transfers, [mint], batchId);

    let threw = false;
    try {
      await sendTx([bridgeIx, edIx]);
    } catch (e: any) {
      threw = true;
      assertTxError(e, "InvalidSigner", "Invalid signer provided");
    }
    expect(threw).to.equal(true);
  });

  it("fails when signatures are below threshold", async () => {
    const batchId = new BN(await fixture.nextBatchId());
    const transfers: TransferItem[] = [{ recipient, mintIndex: 0, amount: new BN(1000) }];
    const msg = makeSignedPayload(batchId, transfers, [177]);
    const signers = validatorSigners.slice(0, Math.max(1, threshold - 1));
    const edIx = buildEd25519BatchIx(signers, msg);
    const bridgeIx = await buildBridgeIx(transfers, [mint], batchId);

    let threw = false;
    try {
      await sendTx([bridgeIx, edIx]);
    } catch (e: any) {
      threw = true;
      assertTxError(
        e,
        "InsufficientSigners",
        "Not enough validators signed this transaction"
      );
    }
    expect(threw).to.equal(true);
  });

  it("passes with threshold valid signatures", async () => {
    const batchId = new BN(await fixture.nextBatchId());
    const amount = new BN(7777);
    const transfers: TransferItem[] = [{ recipient, mintIndex: 0, amount }];
    const msg = makeSignedPayload(batchId, transfers, [177]);
    const signers = validatorSigners.slice(0, threshold);
    const edIx = buildEd25519BatchIx(signers, msg);
    const recipientAta = getAssociatedTokenAddressSync(mint, recipient);
    const before = await fixture.tokenBalances.getBalance(recipientAta);

    const bridgeIx = await buildBridgeIx(transfers, [mint], batchId);
    await sendTx([bridgeIx, edIx]);

    const after = await fixture.tokenBalances.getBalance(recipientAta);
    expect((after - before).toString()).to.equal(amount.toString());

    const ata = await getAccount(provider.connection, recipientAta);
    expect(ata.owner.toBase58()).to.equal(recipient.toBase58());
  });

  describe("expiry slot", () => {
    const sendBatch = async (
      batchId: BN,
      amount: BN,
      expirySlot: bigint,
      signers = validatorSigners.slice(0, threshold),
      feeAmount = 0n
    ) => {
      const transfers: TransferItem[] = [{ recipient, mintIndex: 0, amount }];
      const msg = makeSignedPayload(batchId, transfers, [177], feeAmount, expirySlot);
      const edIx = buildEd25519BatchIx(signers, msg);
      const bridgeIx = await buildBridgeIx(transfers, [mint], batchId);
      await sendTx([bridgeIx, edIx]);
    };

    const pastSlot = async () =>
      BigInt(await provider.connection.getSlot("confirmed")) - 1n;

    it("pays nothing past the expiry slot and uses up the batch id", async () => {
      const batchId = new BN(await fixture.nextBatchId());
      const recipientAta = getAssociatedTokenAddressSync(mint, recipient);
      const before = await fixture.tokenBalances.getBalance(recipientAta);
      const vaultBefore = await provider.connection.getBalance(fixture.pdas.vault());

      await sendBatch(batchId, new BN(1000), await pastSlot(), undefined, 1_000n);

      const after = await fixture.tokenBalances.getBalance(recipientAta);
      expect(after.toString()).to.equal(before.toString());
      expect(await provider.connection.getBalance(fixture.pdas.vault())).to.equal(vaultBefore);

      const vs = await fixture.accounts.getValidatorSet(fixture.pdas.validatorSet());
      expect(vs.lastBatchId.toString()).to.equal(batchId.toString());
    });

    it("rejects an expired batch whose batch id is used up", async () => {
      const batchId = new BN(await fixture.nextBatchId());
      const expired = await pastSlot();
      await sendBatch(batchId, new BN(1000), expired);

      let threw = false;
      try {
        await sendBatch(batchId, new BN(1000), expired);
      } catch (e: any) {
        threw = true;
        assertTxError(e, "InvalidBatchId", "InvalidBatchId");
      }
      expect(threw).to.equal(true);
    });

    it("rejects an expired batch below the signer threshold", async () => {
      const batchId = new BN(await fixture.nextBatchId());
      const lastBefore = (await fixture.accounts.getValidatorSet(fixture.pdas.validatorSet())).lastBatchId;

      let threw = false;
      try {
        await sendBatch(
          batchId,
          new BN(1000),
          await pastSlot(),
          validatorSigners.slice(0, threshold - 1)
        );
      } catch (e: any) {
        threw = true;
        assertTxError(e, "InsufficientSigners", "InsufficientSigners");
      }
      expect(threw).to.equal(true);

      const vs = await fixture.accounts.getValidatorSet(fixture.pdas.validatorSet());
      expect(vs.lastBatchId.toString()).to.equal(lastBefore.toString());
    });

    it("pays when the expiry slot is still ahead", async () => {
      const batchId = new BN(await fixture.nextBatchId());
      const amount = new BN(4242);
      const recipientAta = getAssociatedTokenAddressSync(mint, recipient);
      const before = await fixture.tokenBalances.getBalance(recipientAta);
      const ahead = BigInt(await provider.connection.getSlot("confirmed")) + 150n;

      await sendBatch(batchId, amount, ahead);

      const after = await fixture.tokenBalances.getBalance(recipientAta);
      expect((after - before).toString()).to.equal(amount.toString());
    });
  });

  describe("one program instruction per transaction", () => {
    const buildBridgeRequestIx = async (amount: number) => {
      const feeConfig = await program.account.feeConfig.fetch(
        fixture.pdas.feeConfig()
      );
      const fees = feeConfig.minOperationalFee.add(feeConfig.bridgeFee);
      return await program.methods
        .bridgeRequest(new BN(amount), "receiver", "prime", fees)
        .accountsPartial({
          signer: owner.publicKey,
          signersAta: getAssociatedTokenAddressSync(mint, owner.publicKey),
          vaultAta: getAssociatedTokenAddressSync(mint, vaultPDA, true),
          mint,
          tokenRegistry: fixture.pdas.tokenRegistry(177),
          feeConfig: fixture.pdas.feeConfig(),
          treasury: feeConfig.treasury
        })
        .instruction();
    };

    // Native-SOL increment: the ATA slots are unused, so the signer is a placeholder.
    const buildNativeIncrementIx = async (lamports: number) =>
      await program.methods
        .hotWalletIncrement(new BN(lamports))
        .accountsPartial({
          signer: owner.publicKey,
          signersAta: owner.publicKey,
          vaultAta: owner.publicKey,
          mint: web3.SystemProgram.programId
        })
        .instruction();

    const buildSignedBatch = async (batchId: BN, amount: number) => {
      const transfers: TransferItem[] = [
        { recipient, mintIndex: 0, amount: new BN(amount) }
      ];
      const msg = makeSignedPayload(batchId, transfers, [177]);
      const edIx = buildEd25519BatchIx(validatorSigners.slice(0, threshold), msg);
      const bridgeIx = await buildBridgeIx(transfers, [mint], batchId);
      return [bridgeIx, edIx];
    };

    // Sends the instructions as a v1 (SIMD-0385) transaction, which raises the size limit from
    // 1232 to 4096 bytes, as the relayer does for batches. web3.js only builds legacy and v0
    // messages, so the legacy message is compiled and re-encoded in the v1 layout (see
    // solana-go message_v1.go):
    //   0x81 | header(3) | config mask (u32 LE) | blockhash(32) | num_ix(u8) | num_keys(u8)
    //   | keys | config values | ix headers (program idx u8, num accounts u8, data len u16 LE)
    //   | ix payloads (account indexes, data)
    // followed by the 64-byte signatures, with no length prefix.
    const sendV1Tx = async (instructions: web3.TransactionInstruction[]) => {
      const { blockhash, lastValidBlockHeight } =
        await provider.connection.getLatestBlockhash();
      const legacy = new web3.Transaction();
      instructions.forEach((ix) => legacy.add(ix));
      legacy.feePayer = owner.publicKey;
      legacy.recentBlockhash = blockhash;
      const message = legacy.compileMessage();

      // v1 has no ComputeBudget instructions, and an unset limit means 0, so both are set here.
      const configMask = 0b1100; // compute unit limit | loaded accounts data size
      const computeUnitLimit = 1_400_000;
      const loadedAccountsDataSizeLimit = 64 * 1024 * 1024;

      const u8 = (n: number) => Buffer.from([n]);
      const u16LE = (n: number) => {
        const b = Buffer.alloc(2);
        b.writeUInt16LE(n, 0);
        return b;
      };
      const u32LE = (n: number) => {
        const b = Buffer.alloc(4);
        b.writeUInt32LE(n, 0);
        return b;
      };

      const compiled = message.compiledInstructions;
      const messageBytes = Buffer.concat([
        u8(0x81),
        u8(message.header.numRequiredSignatures),
        u8(message.header.numReadonlySignedAccounts),
        u8(message.header.numReadonlyUnsignedAccounts),
        u32LE(configMask),
        Buffer.from(anchor.utils.bytes.bs58.decode(message.recentBlockhash)),
        u8(compiled.length),
        u8(message.accountKeys.length),
        ...message.accountKeys.map((key) => key.toBuffer()),
        u32LE(computeUnitLimit),
        u32LE(loadedAccountsDataSizeLimit),
        ...compiled.map((ix) =>
          Buffer.concat([
            u8(ix.programIdIndex),
            u8(ix.accountKeyIndexes.length),
            u16LE(ix.data.length)
          ])
        ),
        ...compiled.map((ix) =>
          Buffer.concat([Buffer.from(ix.accountKeyIndexes), Buffer.from(ix.data)])
        )
      ]);

      // The owner is the only signer: fee payer, bridge_request signer and batch payer.
      expect(message.header.numRequiredSignatures).to.equal(1);
      const signature = nacl.sign.detached(messageBytes, owner.payer.secretKey);
      const rawTx = Buffer.concat([messageBytes, Buffer.from(signature)]);

      const txSignature = await provider.connection.sendRawTransaction(rawTx);
      const result = await provider.connection.confirmTransaction(
        { signature: txSignature, blockhash, lastValidBlockHeight },
        "confirmed"
      );
      if (result.value.err) {
        throw new Error(
          `v1 transaction ${txSignature} failed: ${JSON.stringify(result.value.err)}`
        );
      }
      return txSignature;
    };

    const expectRejected = async (
      instructions: web3.TransactionInstruction[],
      send: (ixs: web3.TransactionInstruction[]) => Promise<string> = sendTx
    ) => {
      let threw = false;
      try {
        await send(instructions);
      } catch (e: any) {
        threw = true;
        assertTxError(
          e,
          "MultipleProgramInstructions",
          "Only one instruction of this program is allowed per transaction"
        );
      }
      expect(threw).to.equal(true);
    };

    before("fund the owner with the bridged token", async () => {
      await fixture.mints.mintTo(mint, owner.publicKey, 1_000_000);
    });

    it("accepts a single bridge_request", async () => {
      await sendTx([await buildBridgeRequestIx(10)]);
    });

    it("accepts a single hot_wallet_increment", async () => {
      await sendTx([await buildNativeIncrementIx(1_000)]);
    });

    it("rejects two bridge_request instructions", async () => {
      await expectRejected([
        await buildBridgeRequestIx(10),
        await buildBridgeRequestIx(20)
      ]);
    });

    it("rejects two hot_wallet_increment instructions", async () => {
      await expectRejected([
        await buildNativeIncrementIx(1_000),
        await buildNativeIncrementIx(2_000)
      ]);
    });

    it("rejects a bridge_request together with a hot_wallet_increment", async () => {
      await expectRejected([
        await buildBridgeRequestIx(10),
        await buildNativeIncrementIx(1_000)
      ]);
    });

    it("rejects a batch together with a bridge_request", async () => {
      const batchId = new BN(await fixture.nextBatchId());
      // A full batch beside a bridge_request exceeds the 1232-byte legacy limit.
      await expectRejected(
        [...(await buildSignedBatch(batchId, 100)), await buildBridgeRequestIx(10)],
        sendV1Tx
      );
    });

    it("rejects a batch together with a hot_wallet_increment", async () => {
      const batchId = new BN(await fixture.nextBatchId());
      await expectRejected([
        await buildNativeIncrementIx(1_000),
        ...(await buildSignedBatch(batchId, 100))
      ]);
    });

    it("rejects two batches in one transaction", async () => {
      const batchId = new BN(await fixture.nextBatchId());
      // Two full batches exceed the 1232-byte legacy limit.
      await expectRejected(
        [
          ...(await buildSignedBatch(batchId, 100)),
          ...(await buildSignedBatch(batchId.addn(1), 200))
        ],
        sendV1Tx
      );
    });

    it("still accepts a batch on its own", async () => {
      const batchId = new BN(await fixture.nextBatchId());
      await sendTx(await buildSignedBatch(batchId, 300));
    });
  });
});
