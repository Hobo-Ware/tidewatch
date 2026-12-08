//! The process table: one `ps -axo pid,ppid,lstart,args` parsed into rows, with the parent chain of
//! a pid. Pure; the `System` seam that reads `ps` is `process_system`.

use std::collections::HashMap;

use crate::text::squash;

const ANCESTOR_LIMIT: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessRow {
    pub pid: u32,
    pub ppid: u32,
    pub started: String,
    pub argv: Vec<String>,
}

impl ProcessRow {
    #[must_use]
    pub fn command(&self) -> String {
        self.argv.join(" ")
    }
}

/// `Thu Oct  8 21:57:15 2026` and `Thu Oct 8 21:57:15 2026` are the same time.
#[must_use]
pub fn normalize_start(text: &str) -> String {
    squash(text)
}

#[must_use]
pub fn parse_ps(output: &str) -> Vec<ProcessRow> {
    output.lines().filter_map(parse_ps_line).collect()
}

fn parse_ps_line(line: &str) -> Option<ProcessRow> {
    let mut words = line.split_whitespace();
    let pid = words.next()?.parse().ok()?;
    let ppid = words.next()?.parse().ok()?;
    let start: Vec<&str> = words.by_ref().take(5).collect();
    if start.len() < 5 || !start[3].contains(':') {
        return None;
    }
    Some(ProcessRow {
        pid,
        ppid,
        started: start.join(" "),
        argv: words.map(str::to_owned).collect(),
    })
}

#[derive(Clone, Debug, Default)]
pub struct ProcessTable {
    rows: Vec<ProcessRow>,
    index: HashMap<u32, usize>,
}

impl ProcessTable {
    #[must_use]
    pub fn new(rows: Vec<ProcessRow>) -> Self {
        let index = rows.iter().enumerate().map(|(at, row)| (row.pid, at)).collect();
        Self { rows, index }
    }

    #[must_use]
    pub fn get(&self, pid: u32) -> Option<&ProcessRow> {
        self.index.get(&pid).map(|at| &self.rows[*at])
    }

    pub fn iter(&self) -> impl Iterator<Item = &ProcessRow> {
        self.rows.iter()
    }

    #[must_use]
    pub fn ancestors(&self, pid: u32) -> Vec<&ProcessRow> {
        let mut chain = Vec::new();
        let mut at = self.get(pid).map(|row| row.ppid);
        while let Some(parent) = at.and_then(|ppid| self.get(ppid)) {
            let seen =
                parent.pid == pid || chain.iter().any(|seen: &&ProcessRow| seen.pid == parent.pid);
            if chain.len() >= ANCESTOR_LIMIT || seen {
                break;
            }
            chain.push(parent);
            at = Some(parent.ppid);
        }
        chain
    }

    #[must_use]
    pub fn descends_from(&self, pid: u32, ancestor: u32) -> bool {
        self.ancestors(pid).iter().any(|row| row.pid == ancestor)
    }
}

#[cfg(test)]
mod tests;
