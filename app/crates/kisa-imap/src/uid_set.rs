//! Sets of UIDs as IMAP writes them: `1:5,9,12:14`.

use std::fmt::Write as _;

use kisa_mail::ids::Uid;
use kisa_mail::session::UidSelection;

use crate::wire::number;

/// UIDs in order, each once, as ranges with both ends in them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UidSet {
    ranges: Vec<(Uid, Uid)>,
    is_open: bool,
}

impl UidSet {
    /// `None` when no UID is left: no message has the UID 0.
    pub fn of(uids: &[Uid]) -> Option<Self> {
        let named = uids.iter().filter(|&&uid| uid > 0);
        let set = Self::merge(named.map(|&uid| (uid, uid)).collect());

        (!set.ranges.is_empty()).then_some(set)
    }

    fn merge(mut unsorted: Vec<(Uid, Uid)>) -> Self {
        unsorted.sort_unstable();
        let mut ranges: Vec<(Uid, Uid)> = Vec::new();

        for (first, last) in unsorted {
            match ranges.last_mut() {
                Some((_, end)) if first <= end.saturating_add(1) => *end = last.max(*end),
                _ => ranges.push((first, last)),
            }
        }

        Self {
            ranges,
            is_open: false,
        }
    }

    pub fn select(selection: &UidSelection) -> Option<Self> {
        match selection {
            UidSelection::Uids(uids) => Self::of(uids),
            UidSelection::Range { from, to } => {
                let from = (*from).max(1);
                let last = to.unwrap_or(Uid::MAX);

                (last >= from).then(|| Self {
                    ranges: vec![(from, last)],
                    is_open: to.is_none(),
                })
            }
        }
    }

    /// Reads what a server wrote. `None` when it is not such a set.
    pub fn parse(text: &[u8]) -> Option<Self> {
        let mut ranges = Vec::new();

        for part in text.split(|&byte| byte == b',') {
            let mut ends = part.splitn(2, |&byte| byte == b':');
            let first: Uid = ends.next().and_then(number).filter(|&uid| uid > 0)?;
            let last: Uid = match ends.next() {
                Some(end) => number(end).filter(|&uid| uid > 0)?,
                None => first,
            };
            ranges.push((first.min(last), first.max(last)));
        }

        Some(Self::merge(ranges))
    }

    pub fn contains(&self, uid: Uid) -> bool {
        let after = self.ranges.partition_point(|&(first, _)| first <= uid);

        // `*` names the last message even when its UID is below the start of the range.
        self.is_open || after > 0 && uid <= self.ranges[after - 1].1
    }

    /// The UIDs one by one, or `None` when there are more than `limit`.
    pub fn uids(&self, limit: usize) -> Option<Vec<Uid>> {
        let count: u64 = self
            .ranges
            .iter()
            .map(|&(first, last)| u64::from(last - first) + 1)
            .sum();

        (usize::try_from(count).ok()? <= limit).then(|| {
            self.ranges
                .iter()
                .flat_map(|&(first, last)| first..=last)
                .collect()
        })
    }
}

impl std::fmt::Display for UidSet {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (index, &(first, last)) in self.ranges.iter().enumerate() {
            if index > 0 {
                formatter.write_char(',')?;
            }
            write!(formatter, "{first}")?;
            if self.is_open {
                formatter.write_str(":*")?;
            } else if last > first {
                write!(formatter, ":{last}")?;
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_names_exactly_the_given_messages() {
        let set = |uids: &[Uid]| UidSet::of(uids).map(|set| set.to_string());

        assert_eq!(
            set(&[9, 3, 1, 2, 0, 3, 12, 13, 14]).as_deref(),
            Some("1:3,9,12:14")
        );
        assert_eq!(
            set(&[Uid::MAX, Uid::MAX - 1, 5]).as_deref(),
            Some("5,4294967294:4294967295")
        );
        assert_eq!(set(&[0]), None);
        assert_eq!(set(&[]), None);
    }

    #[test]
    fn a_selection_never_reaches_past_its_ends() {
        let select =
            |from, to| UidSet::select(&UidSelection::Range { from, to }).map(|set| set.to_string());

        assert_eq!(select(0, Some(4)).as_deref(), Some("1:4"));
        assert_eq!(select(7, Some(7)).as_deref(), Some("7"));
        assert_eq!(select(7, None).as_deref(), Some("7:*"));
        assert_eq!(select(7, Some(6)), None);
    }

    #[test]
    fn a_set_from_the_server_is_read_whole_or_not_at_all() {
        let uids = |text: &str| UidSet::parse(text.as_bytes()).and_then(|set| set.uids(100));

        assert_eq!(uids("304,319:320"), Some(vec![304, 319, 320]));
        assert_eq!(uids("5:3"), Some(vec![3, 4, 5]));
        assert_eq!(uids("1:4294967295"), None);
        for damaged in ["", "0", "1:*", "4294967296", "1,,2", "1:2:3", "-1", "1 "] {
            assert_eq!(uids(damaged), None, "{damaged}");
        }
    }
}
