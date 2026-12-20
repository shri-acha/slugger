//! Free-space bookkeeping shared by the atlas (curve arrays) and the packer
//! (texture rows).

/// Free spans `(start, len)` of a 1-D range, sorted by start, never touching.
#[derive(Debug, Default, Clone)]
pub(crate) struct FreeList {
    spans: Vec<(usize, usize)>,
}

impl FreeList {
    /// First-fit: takes `len` from the first span that is big enough.
    pub(crate) fn take(&mut self, len: usize) -> Option<usize> {
        let i = self.spans.iter().position(|&(_, l)| l >= len)?;
        let (start, l) = self.spans[i];
        if l == len {
            self.spans.remove(i);
        } else {
            self.spans[i] = (start + len, l - len);
        }
        Some(start)
    }

    /// Returns a span, merging it with free neighbours.
    pub(crate) fn give(&mut self, start: usize, len: usize) {
        if len == 0 {
            return;
        }
        let i = self.spans.partition_point(|&(s, _)| s < start);
        self.spans.insert(i, (start, len));
        if i + 1 < self.spans.len() && start + len == self.spans[i + 1].0 {
            self.spans[i].1 += self.spans.remove(i + 1).1;
        }
        if i > 0 && self.spans[i - 1].0 + self.spans[i - 1].1 == start {
            self.spans[i - 1].1 += self.spans.remove(i).1;
        }
    }

    /// Removes and returns the last span if it ends exactly at `end`.
    pub(crate) fn pop_tail(&mut self, end: usize) -> Option<(usize, usize)> {
        match self.spans.last() {
            Some(&(s, l)) if s + l == end => self.spans.pop(),
            _ => None,
        }
    }

    pub(crate) fn free_total(&self) -> usize {
        self.spans.iter().map(|&(_, l)| l).sum()
    }
}

/// Allocates runs of texels in a texture `width` texels wide. A run of up to
/// `width` texels sits inside one row; a longer run gets whole new rows,
/// starting at column 0.
#[derive(Debug, Default)]
pub(crate) struct RowAlloc {
    width: usize,
    rows: Vec<FreeList>,
}

impl RowAlloc {
    pub(crate) fn new(width: usize) -> Self {
        Self { width, rows: Vec::new() }
    }

    pub(crate) fn height(&self) -> usize {
        self.rows.len()
    }

    /// Returns the texel index where the run starts.
    pub(crate) fn alloc(&mut self, len: usize) -> usize {
        let w = self.width;
        if len == 0 {
            return 0;
        }
        if len <= w {
            for (r, row) in self.rows.iter_mut().enumerate() {
                if let Some(c) = row.take(len) {
                    return r * w + c;
                }
            }
            let mut row = FreeList::default();
            row.give(len, w - len);
            self.rows.push(row);
            return (self.rows.len() - 1) * w;
        }
        let first = self.rows.len();
        let k = len.div_ceil(w);
        self.rows.resize_with(first + k, FreeList::default);
        self.rows[first + k - 1].give(len - (k - 1) * w, k * w - len);
        first * w
    }

    pub(crate) fn free(&mut self, start: usize, len: usize) {
        let w = self.width;
        let (mut at, end) = (start, start + len);
        while at < end {
            let row_end = (at / w + 1) * w;
            let stop = end.min(row_end);
            self.rows[at / w].give(at % w, stop - at);
            at = stop;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_list_merges_neighbours() {
        let mut f = FreeList::default();
        f.give(0, 4);
        f.give(8, 4);
        f.give(4, 4);
        assert_eq!(f.spans, vec![(0, 12)]);
        assert_eq!(f.take(5), Some(0));
        assert_eq!(f.spans, vec![(5, 7)]);
        assert_eq!(f.take(8), None);
        assert_eq!(f.pop_tail(12), Some((5, 7)));
    }

    #[test]
    fn row_alloc_reuses_freed_space_and_spans_rows_for_big_runs() {
        let mut a = RowAlloc::new(16);
        let x = a.alloc(10);
        let y = a.alloc(10);
        assert_eq!((x, y), (0, 16));
        a.free(x, 10);
        assert_eq!(a.alloc(6), 0);
        assert_eq!(a.alloc(4), 6);
        let big = a.alloc(20);
        assert_eq!((big, a.height()), (32, 4));
        assert_eq!(a.alloc(12), 52);
        a.free(big, 20);
        assert_eq!(a.alloc(16), 32);
    }
}
