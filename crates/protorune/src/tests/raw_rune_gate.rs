//! Both sides of `RAW_RUNE_FIX_HEIGHT`: below it the raw-rune tables must keep
//! what v2.2.1-rc.4 wrote, from it on the upstream v3.0.0 fixes apply.
#[cfg(test)]
mod tests {
    use crate::message::{MessageContext, MessageContextParcel};
    use crate::test_helpers::{self as helpers, clear};
    use crate::{
        check_rune_etch_commitment, default_output, set_raw_rune_fix_height_override, tables,
        Protorune,
    };
    use anyhow::Result;
    use bitcoin::hashes::Hash;
    use bitcoin::script::{Builder, PushBytesBuf};
    use bitcoin::{OutPoint, ScriptBuf, Transaction, WPubkeyHash, Witness};
    use metashrew_core::index_pointer::AtomicPointer;
    use metashrew_support::index_pointer::KeyValuePointer;
    use ordinals::{Edict, Etching, Rune, RuneId, Runestone, Terms};
    use protorune_support::balance_sheet::{
        BalanceSheet, BalanceSheetOperations, ProtoruneRuneId,
    };
    use protorune_support::rune_transfer::RuneTransfer;
    use protorune_support::utils::consensus_encode;
    use std::str::FromStr;
    use wasm_bindgen_test::wasm_bindgen_test;

    const ETCH: u64 = 840_000;

    struct NoMessages(());
    impl MessageContext for NoMessages {
        fn handle(
            _p: &MessageContextParcel,
        ) -> Result<(Vec<RuneTransfer>, BalanceSheet<AtomicPointer>)> {
            Ok((vec![], BalanceSheet::default()))
        }
        fn protocol_tag() -> u128 {
            122
        }
    }

    /// Restores the default gate even if an assertion fails.
    struct Gate;
    impl Gate {
        fn at(height: u64) -> Self {
            set_raw_rune_fix_height_override(Some(height));
            Gate
        }
    }
    impl Drop for Gate {
        fn drop(&mut self) {
            set_raw_rune_fix_height_override(None);
        }
    }

    fn rune_id() -> ProtoruneRuneId {
        ProtoruneRuneId {
            block: ETCH as u128,
            tx: 0,
        }
    }

    fn output() -> bitcoin::TxOut {
        bitcoin::TxOut {
            value: bitcoin::Amount::from_sat(1_000),
            script_pubkey: ScriptBuf::new_p2wpkh(&WPubkeyHash::all_zeros()),
        }
    }

    fn etching() -> Transaction {
        helpers::create_tx_from_runestone(
            Runestone {
                etching: Some(Etching {
                    divisibility: Some(2),
                    premine: Some(1000),
                    rune: Some(Rune::from_str("AAAAAAAAAAAAATESTER").unwrap()),
                    spacers: Some(0),
                    symbol: Some('Z'),
                    turbo: true,
                    terms: Some(Terms {
                        amount: Some(100),
                        cap: Some(5),
                        height: (None, None),
                        offset: (None, None),
                    }),
                }),
                pointer: Some(0),
                edicts: vec![],
                mint: None,
                protocol: None,
            },
            vec![helpers::get_mock_txin(0)],
            vec![output()],
        )
    }

    fn balance(outpoint: OutPoint) -> u128 {
        helpers::get_rune_balance_by_outpoint(outpoint, vec![rune_id()])[0]
    }

    fn remaining() -> u128 {
        let name = tables::RUNES
            .RUNE_ID_TO_ETCHING
            .select(&<ProtoruneRuneId as Into<Vec<u8>>>::into(rune_id()))
            .get();
        tables::RUNES.MINTS_REMAINING.select(&name).get_value()
    }

    fn index(txs: Vec<Transaction>, height: u64) {
        Protorune::index_block::<NoMessages>(helpers::create_block_with_txs(txs), height).unwrap();
    }

    fn spend_without_runestone() -> (u128, u128) {
        clear();
        let etch = etching();
        index(vec![etch.clone()], ETCH);
        let spent = OutPoint {
            txid: etch.compute_txid(),
            vout: 0,
        };
        assert_eq!(balance(spent), 1000);
        let tx = Transaction {
            version: bitcoin::transaction::Version::ONE,
            lock_time: bitcoin::absolute::LockTime::ZERO,
            input: vec![helpers::get_txin_from_outpoint(spent)],
            output: vec![output()],
        };
        assert_eq!(default_output(&tx), 0);
        index(vec![tx.clone()], ETCH + 1);
        (
            balance(spent),
            balance(OutPoint {
                txid: tx.compute_txid(),
                vout: 0,
            }),
        )
    }

    #[wasm_bindgen_test]
    fn plain_spend_moves_runes_only_from_the_gate() {
        {
            let _gate = Gate::at(ETCH + 2);
            assert_eq!(spend_without_runestone(), (0, 0));
        }
        let _gate = Gate::at(ETCH + 1);
        assert_eq!(spend_without_runestone(), (0, 1000));
    }

    fn cenotaph_mint() -> u128 {
        clear();
        index(vec![etching()], ETCH);
        assert_eq!(remaining(), 5);
        let tx = helpers::create_tx_from_runestone(
            Runestone {
                etching: None,
                pointer: Some(0),
                edicts: vec![Edict {
                    id: RuneId { block: 0, tx: 1 },
                    amount: 0,
                    output: 0,
                }],
                mint: Some(RuneId {
                    block: ETCH,
                    tx: 0,
                }),
                protocol: None,
            },
            vec![helpers::get_mock_txin(1)],
            vec![output()],
        );
        index(vec![tx], ETCH + 1);
        remaining()
    }

    #[wasm_bindgen_test]
    fn cenotaph_mint_uses_allowance_only_from_the_gate() {
        {
            let _gate = Gate::at(ETCH + 2);
            assert_eq!(cenotaph_mint(), 5);
        }
        let _gate = Gate::at(ETCH + 1);
        assert_eq!(cenotaph_mint(), 4);
    }

    #[wasm_bindgen_test]
    fn normal_mint_is_the_same_on_both_sides() {
        for gate in [ETCH + 2, ETCH + 1] {
            let _gate = Gate::at(gate);
            clear();
            index(vec![etching()], ETCH);
            let tx = helpers::create_tx_from_runestone(
                Runestone {
                    etching: None,
                    pointer: Some(0),
                    edicts: vec![],
                    mint: Some(RuneId {
                        block: ETCH,
                        tx: 0,
                    }),
                    protocol: None,
                },
                vec![helpers::get_mock_txin(1)],
                vec![output()],
            );
            let txid = tx.compute_txid();
            index(vec![tx], ETCH + 1);
            assert_eq!(remaining(), 4);
            assert_eq!(balance(OutPoint { txid, vout: 0 }), 100);
        }
    }

    #[wasm_bindgen_test]
    fn commitment_from_a_non_taproot_output_counts_only_below_the_gate() {
        clear();
        let commitment = Rune::from_str("AAAAAAAAAAAAATESTER").unwrap().commitment();
        let funding = Transaction {
            version: bitcoin::transaction::Version::ONE,
            lock_time: bitcoin::absolute::LockTime::ZERO,
            input: vec![helpers::get_mock_txin(0)],
            output: vec![output()],
        };
        Protorune::index_outpoints(&helpers::create_block_with_txs(vec![funding.clone()]), ETCH)
            .unwrap();
        let leaf = Builder::new()
            .push_slice(PushBytesBuf::try_from(commitment.clone()).unwrap())
            .into_script();
        let mut control_block = vec![0xc0];
        control_block.extend_from_slice(&[2; 32]);
        let mut input = helpers::get_txin_from_outpoint(OutPoint {
            txid: funding.compute_txid(),
            vout: 0,
        });
        input.witness = Witness::from_slice(&[leaf.as_bytes().to_vec(), control_block]);
        let tx = Transaction {
            version: bitcoin::transaction::Version::ONE,
            lock_time: bitcoin::absolute::LockTime::ZERO,
            input: vec![input],
            output: vec![output()],
        };
        assert!(!consensus_encode(&tx.input[0].previous_output).unwrap().is_empty());
        let _gate = Gate::at(ETCH + 6);
        assert!(check_rune_etch_commitment(&tx, &commitment, ETCH + 5).unwrap());
        assert!(!check_rune_etch_commitment(&tx, &commitment, ETCH + 6).unwrap());
    }
}
