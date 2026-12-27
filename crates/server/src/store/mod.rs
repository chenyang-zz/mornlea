//! Authoritative off-tick persistence workers, filesystem provider, and durability barriers.
//!
//! Record bytes and validation live in `storage`; this module owns queues, leases, and disk I/O.
//!
//! # Invariants
//! - `mailbox`, `loads`, [`scheduler`], and `background` pass bounded immutable requests to one
//!   backend owner with nonblocking tick admission/polling, independent load/save capacities,
//!   and started cancellations charged until drained.
//! - Save cohorts submit whole; only a typed capacity refusal permits ordered prefix halving
//!   (retaining original correlation on the admitted prefix and assigning a child ID to the tail),
//!   and later disk errors preserve earlier durable acknowledgments.
//! - [`disk`] owns codecs, bounded region cache, and exact request identity (`NotFound` is the
//!   only absence signal; failed eviction closes evict the entry while retaining the lease).
//! - [`region_io`] commits dual-bank regions and refreshes selected bank/extents after uncertain
//!   writes; [`atomic_file`] handles same-directory replacement and acknowledges only after file
//!   sync, directory sync, and fallible close succeed.
//! - [`lease`] acquires `world.lock` before metadata or save access; [`recovery`] preserves
//!   backup identity and rejects symlinks; [`shutdown`] freezes new work, drains families in
//!   order, holds the lease until close succeeds, and joins the worker before closing the mailbox.

pub mod atomic_file;
mod background;
pub mod disk;
pub mod io;
pub mod lease;
mod loads;
pub mod mailbox;
pub mod recovery;
pub mod region_io;
pub mod scheduler;
pub mod shutdown;
