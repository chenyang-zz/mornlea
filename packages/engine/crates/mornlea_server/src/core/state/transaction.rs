//! Tick mutation transaction command surface.
use super::*;

pub struct MutationTxn<'ctx, 'auth> {
    pub(super) context: &'ctx mut TickContext<'auth>,
}

impl<'ctx, 'auth> MutationTxn<'ctx, 'auth> {
    pub fn try_place(
        &mut self,
        resolved: ResolvedPlacement,
    ) -> Result<MutationOutcome, RuleReject> {
        self.commit(resolved.into_txn())
    }

    pub fn try_mine(&mut self, resolved: ResolvedMining) -> Result<MutationOutcome, RuleReject> {
        self.commit(resolved.into_txn())
    }

    pub fn try_system(
        &mut self,
        producer: SystemRule,
        writes: Vec<BlockWrite>,
    ) -> Result<MutationOutcome, RuleReject> {
        let tick = self.context.authority.next_tick;
        self.commit(BlockTxn::system(producer, tick, writes))
    }

    /// System block outputs and writes share the same bounded transaction.
    pub fn try_system_with_drops(
        &mut self,
        producer: SystemRule,
        writes: Vec<BlockWrite>,
        drops: DropBatch,
    ) -> Result<MutationOutcome, RuleReject> {
        let tick = self.context.authority.next_tick;
        if !matches!(drops.source,DropSource::System{rule,tick:source_tick,..} if rule==producer && source_tick==tick)
        {
            return Err(RuleReject::Wire(RejectReason::InvalidInput));
        }
        let mut txn = BlockTxn::system(producer, tick, writes);
        txn.drops = Some(drops);
        self.commit(txn)
    }

    fn commit(&mut self, txn: BlockTxn) -> Result<MutationOutcome, RuleReject> {
        let changed = txn
            .writes
            .iter()
            .filter(|write| write.replacement != write.observed.block)
            .map(|write| {
                let mut observed = write.observed;
                observed.block = write.replacement;
                observed.revision = observed.revision.saturating_add(1);
                observed
            })
            .collect();
        let drops_created = txn
            .drops
            .as_ref()
            .map(|drops| drops.stacks.iter().filter(|stack| stack.count != 0).count())
            .unwrap_or(0);
        let inventory_changed = txn.inventory.is_some();
        self.context.stage(RuleEffect::Blocks(txn))?;
        Ok(MutationOutcome {
            changed,
            inventory_changed,
            drops_created,
        })
    }
}
