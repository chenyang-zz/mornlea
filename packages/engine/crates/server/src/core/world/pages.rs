use super::*;

// A route has exactly ten branches. Persistent path copying retains at most
// one current leaf per page; old paths exist only while a save/undo owns them.
// Keeping the fixed leaf inline makes each copied leaf one node allocation.
#[allow(clippy::large_enum_variant)]
pub(super) enum PageNode {
    Branch {
        left: Option<Arc<PageNode>>,
        right: Option<Arc<PageNode>>,
    },
    Leaf([u16; 128]),
}

impl Clone for PageNode {
    fn clone(&self) -> Self {
        match self {
            Self::Branch { left, right } => {
                observe_page_work(1, 0, 0, 0);
                Self::Branch {
                    left: left.clone(),
                    right: right.clone(),
                }
            }
            Self::Leaf(cells) => {
                observe_page_work(0, 1, 0, 0);
                Self::Leaf(*cells)
            }
        }
    }
}

fn observe_page_work(branches: usize, leaves: usize, reads: usize, visits: usize) {
    #[cfg(test)]
    PAGE_WORK.with(|count| {
        let (b, l, r, v) = count.get();
        count.set((b + branches, l + leaves, r + reads, v + visits));
    });
    #[cfg(not(test))]
    let _ = (branches, leaves, reads, visits);
}

pub(super) fn page_leaf(root: &Option<Arc<PageNode>>, page: usize) -> Option<&[u16; 128]> {
    let mut node = root.as_deref()?;
    for bit in (0..10).rev() {
        let PageNode::Branch { left, right } = node else {
            unreachable!("fixed page depth")
        };
        node = if page & (1 << bit) == 0 { left } else { right }.as_deref()?;
    }
    let PageNode::Leaf(cells) = node else {
        unreachable!("terminal page leaf")
    };
    Some(cells)
}

pub(super) fn write_page(
    root: &mut Option<Arc<PageNode>>,
    base: &Chunk,
    page: usize,
    depth: usize,
    offset: usize,
    block: u16,
) {
    assert!(page < 768, "validated chunk cell maps to a page");
    if depth == 10 {
        if root.is_none() {
            let mut cells = [0; 128];
            for (cell, target) in cells.iter_mut().enumerate() {
                let index = page * 128 + cell;
                *target = section_block(&base.sections[index / 4096], index % 4096);
                observe_page_work(0, 0, 1, 0);
            }
            observe_page_work(0, 1, 0, 0);
            *root = Some(Arc::new(PageNode::Leaf(cells)));
        }
        let PageNode::Leaf(cells) = Arc::make_mut(root.as_mut().unwrap()) else {
            unreachable!("terminal page leaf")
        };
        cells[offset] = block;
        return;
    }
    observe_page_work(0, 0, 0, 1);
    if root.is_none() {
        observe_page_work(1, 0, 0, 0);
        *root = Some(Arc::new(PageNode::Branch {
            left: None,
            right: None,
        }));
    }
    let PageNode::Branch { left, right } = Arc::make_mut(root.as_mut().unwrap()) else {
        unreachable!("fixed page depth")
    };
    let child = if page & (1 << (9 - depth)) == 0 {
        left
    } else {
        right
    };
    write_page(child, base, page, depth + 1, offset, block);
}

pub(super) fn visit_pages(
    root: &Option<Arc<PageNode>>,
    index: usize,
    f: &mut impl FnMut(usize, &[u16; 128]),
) {
    match root.as_deref() {
        None => (),
        Some(PageNode::Leaf(cells)) => f(index, cells),
        Some(PageNode::Branch { left, right }) => {
            visit_pages(left, index * 2, f);
            visit_pages(right, index * 2 + 1, f);
        }
    }
}

pub(super) fn apply_cell(
    chunk: &mut Chunk,
    converted: &mut BTreeSet<usize>,
    index: usize,
    block: u16,
) {
    let section_index = index / 4096;
    if converted.insert(section_index) {
        let old = &chunk.sections[section_index];
        let mut packed = vec![0u64; 1024];
        for cell in 0..4096 {
            packed[cell / 4] |= u64::from(section_block(old, cell)) << ((cell % 4) * 15);
        }
        chunk.sections[section_index] = ContainerSnapshot {
            kind: StorageKind::Direct,
            bits: 15,
            single: 0,
            palette: Vec::new(),
            packed,
        };
    }
    let cell = index % 4096;
    let shift = (cell % 4) * 15;
    let word = &mut chunk.sections[section_index].packed[cell / 4];
    *word = (*word & !(0x7fffu64 << shift)) | (u64::from(block) << shift);
}
