//! Test tools that say in several lines what failed. Each reader looks for the tool's own count, and the
//! names it finds have to add up to that count. If they do not, a name is missing or wrong, and one wrong
//! name is worse than none: then a new failure would pass for an old one.

use regex::Regex;
use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};

macro_rules! re {
    ($pattern:expr) => {{
        static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        RE.get_or_init(|| Regex::new($pattern).expect("built-in pattern"))
    }};
}

/// What one tool says about all its runs in this output.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Runs {
    pub passed: u32,
    pub skipped: u32,
    pub broken: u32,
    /// As the tool writes them, once for each failure.
    pub failed: Vec<String>,
    /// Files, where the name alone does not say which test it is.
    pub places: Vec<String>,
    /// Names that several tests can have, each with the file or whatever else tells them apart.
    pub which: Vec<(String, String)>,
}

impl Runs {
    pub fn complete(&self) -> bool {
        self.failed.len() == self.broken as usize
    }
}

pub(super) fn read(text: &str) -> Vec<Runs> {
    let lines: Vec<&str> = text.lines().collect();
    let tools = [
        mocha,
        maven,
        gradle,
        prove,
        minitest,
        test_unit,
        xctest,
        swift_testing,
        ava,
        dotnet,
        exunit,
        rspec,
        crystal,
        phpunit,
        ctest,
        bun,
        dart,
    ];
    tools.iter().filter_map(|t| t(&lines)).collect()
}

/// The same name more than once: in other classes that the tool does not tell, or run again with other
/// settings. Each one stays, so that one failure more does not look like an old one.
pub(super) fn once(names: Vec<String>) -> Vec<String> {
    let mut seen = HashMap::new();
    let mut nth = |n: String| {
        let times = seen.entry(n.clone()).and_modify(|t| *t += 1).or_insert(1);
        if *times == 1 { n } else { format!("{n} (time {times})") }
    };
    names.into_iter().map(&mut nth).collect()
}

/// The name without what [`once`] added.
pub(super) fn bare(name: &str) -> &str {
    re!(r" \(time \d+\)$").find(name).map_or(name, |m| &name[..m.start()])
}

/// Which of the tests with the same name failed: `2 of 3`. Names that only one test has are left out.
fn numbered(all: &[(String, bool)]) -> Vec<(String, String)> {
    let mut total = HashMap::new();
    all.iter().for_each(|(n, _)| *total.entry(n).or_insert(0) += 1);
    let mut seen = HashMap::new();
    let mut out = vec![];
    for (name, bad) in all {
        let nth = seen.entry(name).or_insert(0);
        *nth += 1;
        if *bad && total[name] > 1 {
            out.push((name.clone(), format!("{nth} of {}", total[name])));
        }
    }
    out
}

/// Tests under their groups, each group two further in. `item` has the space before a test, its mark and its
/// title. Every line has to be one of these, or the path that comes out is one that no test has.
fn tree(lines: &[&str], item: &Regex, bad: impl Fn(&str) -> bool) -> Vec<(String, bool)> {
    let (mut out, mut groups) = (vec![], Vec::<(usize, &str)>::new());
    for l in lines {
        let part = l.trim_start();
        let deep = l.len() - part.len();
        if part.is_empty() || deep < 2 {
            continue;
        }
        groups.retain(|g| g.0 < deep);
        if let Some(c) = item.captures(l) {
            let title = c.get(3).map_or("", |m| m.as_str());
            let path: Vec<&str> = groups.iter().map(|g| g.1).chain([title]).collect();
            out.push((path.join(" › "), bad(&c[2])));
        } else {
            groups.push((deep, part.trim_end()));
        }
    }
    out
}

/// What tools say that list every test, also those that passed: see [`numbered`]. Jest and Vitest do that
/// only sometimes. Their names have the file already, so only two tests in one file can share one.
pub(super) fn listed(text: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let point = re!(r"^\s*(not )?ok \d+ - (.+?)(?: # .*)?\s*$");
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let tap: Vec<_> =
        lines.iter().filter_map(|l| point.captures(l)).map(|c| (words(&c[2]), c.get(1).is_some())).collect();
    let mut out = numbered(&tap);
    let heads = |re: &Regex| -> Vec<(usize, String)> {
        lines.iter().enumerate().filter_map(|(i, l)| Some((i, re.captures(l)?[1].to_string()))).collect()
    };
    let jest = heads(re!(r"^ ?(?:FAIL|PASS) +(\S.*?)(?: \([\d.]+ ?m?s[^()]*\))?$"));
    let item = re!(r"^( {2,})([✓✕○✎]) (?:skipped |todo )?(.+?)(?: \(\d[\d.]* m?s\))?$");
    for (n, (at, file)) in jest.iter().enumerate() {
        let part = &lines[at + 1..jest.get(n + 1).map_or(lines.len(), |j| j.0)];
        let end = part.iter().position(|l| l.starts_with("  ● ")).unwrap_or(part.len());
        let found = numbered(&tree(&part[..end], item, |m| m == "✕"));
        out.extend(found.into_iter().map(|(n, w)| (format!("{file} › {n}"), w)));
    }
    let vitest = heads(re!(r"^ ❯ (\S.*?) \(\d+ tests?\b.*\).*$"));
    let item = re!(r"^( {3,})([✓×↓✗]) (.+?)(?: \d+ms)?$");
    for (at, file) in vitest {
        let part = lines[at + 1..].iter().take_while(|l| l.starts_with("   "));
        let all: Vec<_> = part
            .filter_map(|l| item.captures(l))
            .map(|c| (format!("{file} > {}", &c[3]), "×✗".contains(&c[2])))
            .collect();
        out.extend(numbered(&all));
    }
    out
}

/// What the test runner of Node says failed.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Node {
    /// File, groups and title.
    pub names: Vec<String>,
    /// How many it counts. A test around others fails with them and is counted, but it has no name here.
    pub count: u32,
    /// The names add up to that.
    pub whole: bool,
    pub which: Vec<(String, String)>,
}

/// A test or a group in the output of Node. It comes after all that is in it.
#[derive(Default)]
struct Point<'a> {
    deep: usize,
    /// The groups around it, and its title.
    path: Vec<String>,
    /// The line without the space before it. `None` for TAP.
    line: Option<&'a str>,
    bad: bool,
    group: bool,
    /// In TAP: it is a `describe`, and it failed only because of what is in it.
    suite: bool,
    follows: bool,
    file: Option<String>,
}

/// Node writes one of these two, and it says nowhere which file a test that passed is in:
/// ```text
///     not ok 1 - adds                         ▶ cart
///       ---                                     ✖ adds (0.4ms)
///       type: 'test'                          ✖ cart (0.8ms)
///       location: '/w/test/a.test.js:4:3'     ℹ suites 1
///       ...                                   ℹ fail 1
/// not ok 1 - cart                             ✖ failing tests:
/// # suites 1                                  test at test/a.test.js:4:3
/// # fail 1                                    ✖ adds (0.4ms)
/// ```
pub(super) fn node(text: &str) -> Option<Node> {
    let lines: Vec<&str> = text.lines().collect();
    let sum = |re: &Regex| total::<1>(re, &lines).map(|n| n[0]);
    let suites = sum(re!(r"^(?:#|ℹ) suites (\d+)$"))?;
    let tests = sum(re!(r"^(?:#|ℹ) tests (\d+)$")).unwrap_or(0);
    let count = sum(re!(r"^(?:#|ℹ) (?:fail|cancelled) (\d+)$")).unwrap_or(0);
    let in_tap = sum(re!(r"^# (?:fail|cancelled) (\d+)$")).unwrap_or(0);
    let tap = re!(r"^( *)(not ok|ok) \d+ - (.*?)( # (?:SKIP|TODO|EXPECTED FAILURE)\b.*)?$");
    let spec = re!(r"^( *)([✔✖﹣⚠▶]) (.+)$");
    let time = re!(r"^(.*) \(\d[\d.]*ms\)( # .*)?$");
    let known = re!(r"^( +)(type|location|failureType): '(.*)'$");
    let mut all: Vec<Point> = vec![];
    let mut list: Vec<(String, &str)> = vec![];
    for (i, l) in lines.iter().enumerate() {
        let mut p = if let Some(c) = tap.captures(l) {
            let title = c[3].replace("\\#", "#").replace("\\\\", "\\");
            let deep = c[1].len();
            let bad = &c[2] == "not ok" && c.get(4).is_none();
            let mut p = Point { deep, path: vec![title], bad, ..Point::default() };
            for l in lines[i + 1..].iter().take_while(|l| l.trim() != "...").take_while(|l| !tap.is_match(l))
            {
                // What an error says stands further in.
                match known.captures(l).filter(|k| k[1].len() == deep + 2) {
                    Some(k) if &k[2] == "type" => p.suite = &k[3] == "suite",
                    Some(k) if &k[2] == "location" => p.file = Some(place(&k[3])),
                    Some(k) => p.follows = &k[3] == "subtestsFailed",
                    None => {}
                }
            }
            p
        } else if let Some(c) = spec.captures(l).filter(|_| *l != "✖ failing tests:") {
            let timed = time.captures(&c[3]);
            // Before a group, only its name.
            if &c[2] == "▶" && timed.is_none() {
                continue;
            }
            let line = l.trim();
            let (title, note) = match &timed {
                Some(t) => (t[1].to_string(), t.get(2).is_some()),
                None => (c[3].to_string(), c[3].ends_with(" # TODO") || c[3].ends_with(" # SKIP")),
            };
            let at = i.checked_sub(1).and_then(|i| lines[i].strip_prefix("test at "));
            if let Some(at) = at {
                if &c[2] == "✖" && !note {
                    list.push((place(at), line));
                }
                continue;
            }
            let bad = &c[2] == "✖" && !note;
            Point { deep: c[1].len(), path: vec![title], line: Some(line), bad, ..Point::default() }
        } else {
            continue;
        };
        for inner in all.iter_mut().rev().take_while(|q| q.deep > p.deep) {
            inner.path.insert(0, p.path[0].clone());
            p.group = true;
        }
        all.push(p);
    }
    let mut whole = all.len() as u32 >= tests.saturating_add(suites);
    whole &= all.iter().filter(|p| p.line.is_none() && p.bad && !p.suite).count() == in_tap as usize;
    // Of tests with the same line, the first in the list is the first above. An older version marks a group
    // that failed like all others.
    let words = |l: &str| l.trim_start_matches(['✖', '▶']).to_string();
    let mut by_line = HashMap::<String, VecDeque<usize>>::new();
    for (i, p) in all.iter().enumerate() {
        if let Some(l) = p.line.filter(|l| l.starts_with(['✖', '▶'])) {
            by_line.entry(words(l)).or_default().push_back(i);
        }
    }
    let named = list.len() as u32;
    for (file, line) in list {
        match by_line.get_mut(&words(line)).and_then(VecDeque::pop_front) {
            Some(i) => (all[i].file, all[i].bad) = (Some(file), true),
            None => whole = false,
        }
    }
    for p in all.iter_mut().filter(|p| p.line.is_some() && p.file.is_none()) {
        whole &= !p.bad || p.group;
        p.follows = true;
    }
    let around = all.iter().filter(|p| p.line.is_some() && p.group && p.follows).count() as u32;
    let in_spec = count - in_tap.min(count);
    whole &= in_spec <= named + around && named <= in_spec.saturating_add(suites);
    let title = |p: &Point| {
        let path = p.path.join(" › ").split_whitespace().collect::<Vec<_>>().join(" ");
        match &p.file {
            // A file that could not run has its own name.
            Some(f) if *f != path && !path.ends_with(&format!("/{f}")) => format!("{f} › {path}"),
            Some(f) => f.clone(),
            None => path,
        }
    };
    let listed: Vec<(String, bool)> = all.iter().map(|p| (p.path.join(" › "), p.bad && !p.follows)).collect();
    let bad: Vec<&Point> = all.iter().filter(|p| p.bad && !p.follows).collect();
    // `numbered` leaves out names that only one test has.
    let mut twins = HashMap::<String, VecDeque<String>>::new();
    numbered(&listed).into_iter().for_each(|(n, w)| twins.entry(n).or_default().push_back(w));
    let which = bad.iter().filter_map(|p| {
        let nth = twins.get_mut(&p.path.join(" › "))?.pop_front()?;
        Some((title(p), nth))
    });
    let which = which.collect();
    Some(Node { names: once(bad.into_iter().map(title).collect()), count, whole, which })
}

/// Without the line and the column.
fn place(at: &str) -> String {
    re!(r"(?::\d+){1,2}$").replace(at, "").into_owned()
}

/// pnpm runs several scripts at once and puts `folder script: ` before each line. This puts the lines of
/// each script together again, without that.
pub(super) fn unmixed(text: &str) -> Cow<'_, str> {
    let started = re!(r"(?m)^(\S+ [\w:.-]+)\$ ");
    let mut scripts: Vec<String> = started.captures_iter(text).map(|c| format!("{}:", &c[1])).collect();
    scripts.sort();
    scripts.dedup();
    if scripts.is_empty() {
        return ctest_output(text.into());
    }
    let mut parts = vec![String::new(); scripts.len() + 1];
    for l in text.lines() {
        let own = |s: &String| l.strip_prefix(s.as_str()).filter(|r| r.is_empty() || r.starts_with(' '));
        let found = scripts.iter().enumerate().find_map(|(i, s)| Some((i + 1, own(s)?)));
        let (i, l) = found.map_or((0, l), |(i, l)| (i, l.strip_prefix(' ').unwrap_or(l)));
        parts[i] += l;
        parts[i].push('\n');
    }
    ctest_output(parts.concat().into())
}

/// The numbers in a line, 0 where the tool leaves one out.
fn numbers<const N: usize>(re: &Regex, line: &str) -> Option<[u32; N]> {
    let c = re.captures(line)?;
    let mut out = [0; N];
    for (i, n) in out.iter_mut().enumerate() {
        *n = c.get(i + 1).map_or(Some(0), |m| m.as_str().parse().ok())?;
    }
    Some(out)
}

/// The numbers of all lines like this, added up.
fn total<const N: usize>(re: &Regex, lines: &[&str]) -> Option<[u32; N]> {
    let add = |a: [u32; N], b: [u32; N]| std::array::from_fn(|i| a[i].saturating_add(b[i]));
    lines.iter().filter_map(|l| numbers(re, l)).reduce(add)
}

fn names(re: &Regex, lines: &[&str]) -> Vec<String> {
    lines.iter().filter_map(|l| Some(re.captures(l)?[1].to_string())).collect()
}

/// ```text
///   2 passing (2s)
///   1 failing
///
///   1) login
///        when the password is wrong
///          says so:
/// ```
fn mocha(lines: &[&str]) -> Option<Runs> {
    let count = |i: usize, re: &Regex| numbers::<1>(re, lines.get(i)?).map(|n| n[0]);
    let mut out = None;
    let (mut i, mut start) = (0, 0);
    while i < lines.len() {
        let Some(passed) = count(i, re!(r"^  (\d+) passing(?: \(\S+\))?$")) else {
            i += 1;
            continue;
        };
        i += 1;
        let run = out.get_or_insert(Runs::default());
        run.passed += passed;
        let item = re!(r"^( {2,})(\d+\)|[✔✓√-]) (.+?)(?: \(\d+ms\))?$");
        let all = tree(&lines[start..i - 1], item, |m| m.ends_with(')'));
        run.which.extend(numbered(&all));
        if let Some(n) = count(i, re!(r"^  (\d+) pending$")) {
            run.skipped += n;
            i += 1;
        }
        let Some(broken) = count(i, re!(r"^  (\d+) failing$")) else { continue };
        run.broken += broken;
        for n in 1..=broken {
            let head = format!("  {n}) ");
            let Some(at) = lines[i..].iter().position(|l| l.starts_with(&head)) else { break };
            i += at;
            let mut title = vec![&lines[i][head.len()..]];
            i += 1;
            // Each part of the title stands two further in than the one before. What went wrong does not.
            while let Some(l) = lines.get(i) {
                let part = l.trim_start_matches(' ');
                if part.is_empty() || l.len() - part.len() != 5 + 2 * title.len() {
                    break;
                }
                title.push(part);
                i += 1;
            }
            if let Some(name) = title.join(" › ").strip_suffix(':') {
                // Some reporters list no tests. Then only the file can tell two with the same name apart.
                if !all.iter().any(|(n, _)| n == name) {
                    let file = re!(r"(?:at (?:async )?Context\.\S+ \(|resolves\. \()(.+?)(?::\d+)*\)$");
                    let said = lines[i..].iter().take_while(|l| !re!(r"^  \d+\) ").is_match(l));
                    let at = said.filter_map(|l| file.captures(l)).next();
                    run.which.extend(at.map(|c| (name.to_string(), c[1].to_string())));
                }
                run.failed.push(name.into());
            }
        }
        start = i;
    }
    out
}

fn maven(lines: &[&str]) -> Option<Runs> {
    // The lines of each class say how long it took, too.
    let sum = re!(r"^(?:\[\w+\] )?Tests run: (\d+), Failures: (\d+), Errors: (\d+), Skipped: (\d+)$");
    let [ran, failures, errors, skipped] = total(sum, lines)?;
    let new = re!(r"^\[ERROR\] ([\w$.]+\S.*?) -- Time elapsed: [\d.,]+ s <<< (?:ERROR|FAILURE)!$");
    let broken = failures + errors;
    let passed = ran.checked_sub(broken + skipped)?;
    Some(Runs { passed, skipped, broken, failed: names(new, lines), ..Runs::default() })
}

fn gradle(lines: &[&str]) -> Option<Runs> {
    let sum = re!(r"^(\d+) tests? completed, (\d+) failed(?:, (\d+) skipped)?$");
    let [ran, broken, skipped] = total(sum, lines)?;
    let failed = names(re!(r"^([^\s>].* > .+) FAILED$"), lines);
    Some(Runs { passed: ran.checked_sub(broken + skipped)?, skipped, broken, failed, ..Runs::default() })
}

/// Perl's prove counts top-level tests. A subtest's own diagnostics are indented.
/// Check the names against each file separately: two files can have a test with the same name.
fn prove(lines: &[&str]) -> Option<Runs> {
    let [ran] = total(re!(r"^Files=\d+,\s+Tests=(\d+),"), lines)?;
    if lines.iter().any(|l| re!(r"^(?:not )?ok\s+\d+\b").is_match(l)) {
        return None; // prove -v prints the individual TAP results too.
    }
    let summary = re!(r"^(\S.*?)\s+\(Wstat: (\d+)(?: \([^)]+\))? Tests: \d+ Failed: (\d+)\)$");
    let mut expected = HashMap::<&str, u32>::new();
    let mut broken = 0u32;
    let mut whole = true;
    for line in lines {
        if let Some(c) = summary.captures(line) {
            let n = c[3].parse::<u32>().ok()?;
            broken = broken.checked_add(n)?;
            // Test::More ends with the number of failed tests, 254 at most. With any other end, something else
            // went wrong in this file too, such as a `die` after the last test, and that has no name.
            let end = c[2].parse::<u32>().ok()?;
            whole &= end == 0 || end == n.min(254) << 8;
            *expected.entry(c.get(1)?.as_str()).or_default() += n;
        } else if line.trim_start().starts_with("Parse errors:") {
            whole = false;
        }
    }
    if expected.is_empty() && !lines.contains(&"All tests successful.") {
        return None;
    }
    let mut out = Runs { passed: ran.checked_sub(broken)?, broken, ..Runs::default() };
    let name = re!(r"^#\s+Failed test '(.+)'$");
    let place = re!(r"^#\s+at (.+) line \d+\.$");
    for (i, line) in lines.iter().enumerate() {
        if !re!(r"^#\s+Failed test\b").is_match(line) {
            continue;
        }
        let Some(test) = name.captures(line) else {
            whole = false;
            break;
        };
        let Some(at) = lines.get(i + 1).and_then(|l| place.captures(l)) else {
            whole = false;
            break;
        };
        let Some(left) = expected.get_mut(&at[1]).filter(|n| **n > 0) else {
            whole = false;
            break;
        };
        *left -= 1;
        out.failed.push(format!("{} > {}", &at[1], &test[1]));
    }
    if !whole || expected.values().any(|&n| n != 0) {
        out.failed.clear();
    }
    Some(out)
}

fn minitest(lines: &[&str]) -> Option<Runs> {
    let sum = re!(r"^(\d+) runs, \d+ assertions, (\d+) failures, (\d+) errors, (\d+) skips$");
    let [ran, failures, errors, skipped] = total(sum, lines)?;
    let head = re!(r"^ +\d+\) (?:Failure|Error):$");
    let name = re!(r"^(\S.*?#.+?)(?: \[[^\[\]]+:\d+\])?:$");
    let mut failed = vec![];
    for (i, _) in lines.iter().enumerate().filter(|(_, l)| head.is_match(l)) {
        let Some(c) = lines.get(i + 1).and_then(|l| name.captures(l)) else { continue };
        // The number moves when somebody adds a test before this one.
        failed.push(re!(r"#test_\d{4}_").replace(&c[1], "#").into_owned());
    }
    let broken = failures + errors;
    Some(Runs { passed: ran.checked_sub(broken + skipped)?, skipped, broken, failed, ..Runs::default() })
}

/// ```text
/// ===============================================================================
/// Failure: test_total(Shop::PriceTest):
///   <true> expected but was
/// ===============================================================================
/// Pending: test_later(CartTest): later
/// ===============================================================================
/// 8 tests, 5 assertions, 3 failures, 1 errors, 1 pendings, 1 omissions, 0 notifications
/// ```
/// Pending tests and omissions count as skipped. A failure is a `Failure:` or `Error:` line under a line of
/// `=`: the project's own messages can start with those words too, but they are not under such a line.
fn test_unit(lines: &[&str]) -> Option<Runs> {
    let sum = re!(
        r"^(\d+) tests?, \d+ assertions?, (\d+) failures?, (\d+) errors?, (\d+) pendings?, (\d+) omissions?, \d+ notifications?$"
    );
    let [ran, failures, errors, pendings, omissions] = total(sum, lines)?;
    let rule = re!(r"^=+$");
    // The name is the test and its class, and a message can follow after a `:`. The class starts with a capital
    // letter, and the name or the message can hold a `(Word)` too. When two places could be the class, it is not
    // clear where the name ends, so no name is given.
    let class = re!(r"\([A-Z][\w:]*\)(?::|$)");
    let failed: Vec<String> = lines
        .windows(2)
        .filter(|w| rule.is_match(w[0]))
        .filter_map(|w| {
            let line = w[1].strip_prefix("Failure: ").or_else(|| w[1].strip_prefix("Error: "))?;
            let mut ends = class.find_iter(line);
            let end = ends.next()?;
            if ends.next().is_some() {
                return None;
            }
            let name = &line[..end.end()];
            Some(name.strip_suffix(':').unwrap_or(name).to_string())
        })
        .collect();
    let broken = failures.checked_add(errors)?;
    let skipped = pendings.checked_add(omissions)?;
    let passed = ran.checked_sub(broken.checked_add(skipped)?)?;
    Some(Runs { passed, skipped, broken, failed, ..Runs::default() })
}

/// It counts what went wrong and not the tests that failed, so the lines of the tests are counted here.
fn xctest(lines: &[&str]) -> Option<Runs> {
    let all = re!(r"^Test Suite '(?:All|Selected) tests' (?:passed|failed) at ");
    let sum = re!(r"^\s*Executed (\d+) tests?, with ");
    let ran = |i: usize| Some(numbers::<1>(sum, lines.get(i + 1)?)?[0]);
    let ran = (0..lines.len()).filter(|i| all.is_match(lines[*i])).filter_map(ran).reduce(|a, b| a + b)?;
    let (mut passed, mut skipped, mut failed) = (0, 0, vec![]);
    let case = re!(r"Test Case '(?:-\[(.+)\]|(.+))' (passed|failed|skipped) \([\d.]+ seconds\)\.?$");
    for c in lines.iter().filter_map(|l| case.captures(l)) {
        match &c[3] {
            "passed" => passed += 1,
            "skipped" => skipped += 1,
            // `-[Tests.Login testMail]` on a Mac is `Login.testMail` on Linux.
            _ => failed.push(match (c.get(1), c.get(2)) {
                (Some(mac), _) => mac.as_str().replace(' ', "."),
                (_, linux) => linux.map_or("", |m| m.as_str()).into(),
            }),
        }
    }
    let broken = ran.checked_sub(passed + skipped)?;
    Some(Runs { passed, skipped, broken, failed, ..Runs::default() })
}

fn swift_testing(lines: &[&str]) -> Option<Runs> {
    let sum = re!(r"^\S+ +Test run with (\d+) tests?(?: in \d+ suites?)? (?:passed|failed) after ");
    // It speaks up in packages that have only XCTest, too.
    let [ran] = total(sum, lines).filter(|n| n[0] > 0)?;
    let skipped =
        lines.iter().filter(|l| re!(r"^\S+ +Test \S.* skipped(?:\.|: .*)$").is_match(l)).count() as u32;
    let passed = re!(r"^\S+ +Test (\S.*?)(?: with \d+ test cases?)? passed after [\d.]+ seconds");
    let mut good = names(passed, lines);
    good.retain(|n| !n.starts_with("run with "));
    let passed = good.len() as u32;
    let failed =
        re!(r"^\S+ +Test (\S.*?)(?: with \d+ test cases?)? failed after [\d.]+ seconds with \d+ issues?");
    let mut failed = names(failed, lines);
    failed.retain(|n| !n.starts_with("run with "));
    // It does not say the suite. Where one of two tests with the same name passed, nobody can tell which.
    if failed.iter().any(|n| good.contains(n)) {
        failed.clear();
    }
    let places = re!(r"^\S+ +Test \S.* recorded an issue(?: with .+)? at ([^\s:]+\.swift):\d+:\d+: ");
    let broken = ran.checked_sub(passed + skipped)?;
    let mut places = names(places, lines);
    places.dedup();
    let issue = re!(
        r"^\S+ +Test (\S.*?)(?: with \d+ test cases?)? recorded an issue(?: with .+)? at ([^\s:]+\.swift):\d+:\d+: "
    );
    // The file of an issue can be one with helpers, so it only counts where two tests that failed share a name.
    let shared = |n: &str| failed.iter().filter(|f| *f == n).count() > 1;
    let which = lines.iter().filter_map(|l| issue.captures(l));
    let which = which.filter(|c| shared(&c[1])).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    Some(Runs { passed, skipped, broken, failed, places, which })
}

fn ava(lines: &[&str]) -> Option<Runs> {
    let sum = |what: &Regex| total::<1>(what, lines).map(|n| n[0]);
    let broken = sum(re!(r"^  (\d+) tests? failed$"));
    let passed = sum(re!(r"^  (\d+) tests? passed$"));
    let list = re!(r"^  ✘ \[fail\]: (.+?)$");
    let known = re!(r"^  ✔ \[expected fail\] ");
    let good = |l: &&&str| l.starts_with("  ✔ ") && !known.is_match(l);
    // Others say `3 tests failed` too. When some failed, it leaves out how many passed.
    let listed = lines.iter().filter(good).count() as u32;
    // What went wrong outside the tests has no name, so then the names do not add up.
    let outside =
        re!(r"^  (\d+) (?:uncaught exceptions?|unhandled rejections?|lifecycle functions? failed)$");
    let broken = broken.into_iter().chain(sum(outside)).reduce(|a, b| a + b);
    if broken.is_none() && (passed.is_none() || passed != Some(listed)) {
        return None;
    }
    let left =
        [re!(r"^  (\d+) tests? skipped$"), re!(r"^  (\d+) tests? todo$"), re!(r"^  (\d+) known failures?$")];
    let mut out = Runs {
        passed: listed,
        skipped: left.iter().filter_map(|r| sum(r)).sum(),
        broken: broken.unwrap_or(0),
        ..Runs::default()
    };
    // In the list the message follows the name. Below, the name has a line of its own.
    let below = lines.iter().position(|l| *l == "  ─").map_or(&[][..], |i| &lines[i..]);
    let alone =
        |w: &[&str]| w[0].is_empty() && w[2].is_empty() && w[1].starts_with("  ") && !w[1].starts_with("   ");
    let titles: Vec<&str> = below.windows(3).filter(|w| alone(w)).map(|w| w[1].trim()).collect();
    for l in names(list, lines) {
        let is = |t: &&&str| l.trim_end() == **t || l.strip_prefix(**t).is_some_and(|r| r.starts_with(' '));
        out.failed.extend(titles.iter().filter(is).max_by_key(|t| t.len()).map(|t| t.to_string()));
    }
    Some(out)
}

/// `dotnet test`, with xUnit and others.
fn dotnet(lines: &[&str]) -> Option<Runs> {
    let sum =
        re!(r"^(?:Failed|Passed|Skipped)! +- Failed: +(\d+), Passed: +(\d+), Skipped: +(\d+), Total: +\d+,");
    let [broken, passed, skipped] = total(sum, lines)?;
    let mut failed = names(re!(r"^  Failed (\S.*) \[[^\[\]]+\]$"), lines);
    // Some tools leave out the class, and then two tests can have the same name.
    failed.retain(|n| n.split('(').next().is_some_and(|n| n.contains('.')));
    // Two test programs that run at once can write into each other's lines.
    failed.retain(|n| !n.contains("[xUnit.net ") && !n.contains("[FAIL]"));
    // The same tests can run with several versions of .NET, and each run ends with a line that says which.
    let run = re!(r"^(?:Failed|Passed)! .*? - (\S+\.dll \(.+\))$");
    let (mut open, mut which) = (vec![], vec![]);
    for l in lines {
        if let Some(c) = run.captures(l) {
            which.extend(open.drain(..).map(|n: String| (n, c[1].to_string())));
        } else {
            open.extend(names(re!(r"^  Failed (\S.*) \[[^\[\]]+\]$"), &[l]));
        }
    }
    which.retain(|(n, _)| failed.iter().filter(|f| *f == n).count() > 1);
    Some(Runs { passed, skipped, broken, failed, which, ..Runs::default() })
}

fn exunit(lines: &[&str]) -> Option<Runs> {
    let sum = re!(r"^((?:\d+ (?:doctests?|properties|property|tests?), )+)(\d+) failures?((?:, \d+ \w+)*)$");
    let number = re!(r"\d+");
    let add = |s: &str| number.find_iter(s).filter_map(|n| n.as_str().parse::<u32>().ok()).sum::<u32>();
    let mut out: Option<Runs> = None;
    for c in lines.iter().filter_map(|l| sum.captures(l)) {
        let run = out.get_or_insert(Runs::default());
        let (ran, broken) = (add(&c[1]), add(&c[2]));
        // Tests whose setup failed. They have no names, so the names will not add up.
        let invalid = re!(r"(\d+) invalid").captures(&c[3]).map_or(0, |c| add(&c[1]));
        let skipped = add(&c[3]) - invalid;
        run.passed += ran.checked_sub(broken + invalid + skipped)?;
        run.skipped += skipped;
        run.broken += broken + invalid;
    }
    let mut out = out?;
    let name = re!(r"^ +\d+\) (\S.* \([\w.]+\))$");
    let place = re!(r"^     \S+\.exs?:\d+$");
    let failed = lines.windows(2).filter(|w| place.is_match(w[1])).filter_map(|w| name.captures(w[0]));
    out.failed = failed.map(|c| c[1].to_string()).collect();
    Some(out)
}

fn phpunit(lines: &[&str]) -> Option<Runs> {
    let ok = re!(r"^OK \((\d+) tests?, \d+ assertions?\)$");
    let sum = re!(r"^Tests: (\d+), Assertions: \d+((?:, [A-Za-z ]+: \d+)*)\.$");
    let part = re!(r", ([A-Za-z ]+): (\d+)");
    let mut out: Option<Runs> = None;
    for &l in lines {
        if let Some([ran]) = numbers::<1>(ok, l) {
            let run = out.get_or_insert(Runs::default());
            run.passed = run.passed.saturating_add(ran);
        } else if let Some(c) = sum.captures(l) {
            let ran: u32 = c[1].parse().ok()?;
            let (mut broken, mut skipped) = (0u32, 0u32);
            for p in part.captures_iter(&c[2]) {
                let n: u32 = p[2].parse().ok()?;
                match &p[1] {
                    "Errors" | "Failures" => broken = broken.saturating_add(n),
                    "Skipped" | "Incomplete" => skipped = skipped.saturating_add(n),
                    _ => {}
                }
            }
            let passed = ran.saturating_sub(broken.saturating_add(skipped));
            let run = out.get_or_insert(Runs::default());
            run.passed = run.passed.saturating_add(passed);
            run.skipped = run.skipped.saturating_add(skipped);
            run.broken = run.broken.saturating_add(broken);
        }
    }
    let mut out = out?;
    let want = re!(r"^There (?:was (1) (?:error|failure)|were (\d+) (?:errors|failures)):$");
    let section = re!(r"^There (?:was|were) \d+ .+:$");
    let footer = re!(r"^(?:FAILURES!|ERRORS!|WARNINGS!|OK, but .+!)$");
    let numbered = re!(r"^(\d+)\) (\S.*)$");
    let test_name = re!(r"^(?:[\w\\]+::\S+(?: with data set .+)?|\S+\.phpt)$");
    // After the number or the name of a data set comes the data, which can be another one each time.
    let data = re!(r#"^(.+? with data set (?:#\d+|"[^"]*"))(?: .*)?$"#);
    let mut expect: Option<(u32, u32)> = None;
    let mut boundary = false;
    for &l in lines {
        if let Some(c) = want.captures(l) {
            let count: u32 = c.get(1).or_else(|| c.get(2))?.as_str().parse().ok()?;
            expect = Some((1, count));
            boundary = true;
        } else if section.is_match(l)
            || footer.is_match(l)
            || ok.is_match(l)
            || sum.is_match(l)
            || (boundary && l == "--")
        {
            expect = None;
            boundary = false;
        } else if l.is_empty() {
            boundary = true;
        } else if let Some((next, max)) = expect {
            if boundary && let Some(c) = numbered.captures(l) {
                let n: u32 = c[1].parse().unwrap_or(0);
                let rest = c[2].trim();
                if test_name.is_match(rest) {
                    let rest = data.captures(rest).map_or(rest, |c| c.get(1).map_or(rest, |m| m.as_str()));
                    if n == next && next <= max {
                        out.failed.push(rest.to_string());
                        expect = Some((next + 1, max));
                    } else if n > max {
                        out.failed.push(rest.to_string());
                    }
                }
            }
            boundary = false;
        }
    }
    Some(out)
}

/// Older CTest always says how many failed. Newer versions omit the zero.
fn ctest_count(line: &str) -> Option<(u32, u32)> {
    let (percent, tail) = line.split_once("% tests passed")?;
    let (counts, ran) = tail.split_once(" out of ")?;
    let broken = match counts {
        "" if percent == "100" => 0,
        s => s.strip_prefix(", ")?.strip_suffix(" tests failed")?.parse().ok()?,
    };
    let ran = ran.parse::<u32>().ok()?;
    (percent.parse::<u8>().ok()? <= 100 && broken <= ran).then_some((ran, broken))
}

/// With --output-on-failure a test can print a whole other tool's results. Hide the body from
/// *all* readers, including the single-line ones. Keep unrelated output on either side.
fn ctest_output(text: Cow<'_, str>) -> Cow<'_, str> {
    if !text.contains("Test project ") || !text.contains("% tests passed") {
        return text;
    }
    let mut kept = String::with_capacity(text.len());
    let mut start = None;
    for line in text.split_inclusive('\n') {
        if line.starts_with("Test project ") {
            start = Some(kept.len());
        } else if line.starts_with("Total Test time (real)") {
            start = None;
        } else if let Some(i) = start
            && ctest_count(line.trim_end()).is_some()
        {
            kept.truncate(i);
        }
        kept.push_str(line);
    }
    kept.into()
}

/// Both the name and the optional labels can contain parentheses. Only accept an unambiguous
/// status. A platform-specific exception we do not know can still count as a failure.
fn ctest_name(entry: &str) -> Option<&str> {
    let mut name = None;
    for (i, _) in entry.match_indices(" (") {
        let Some((status, rest)) = entry[i + 2..].split_once(')') else { break };
        if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            continue;
        }
        if matches!(
            status,
            "Failed"
                | "Timeout"
                | "Not Run"
                | "SEGFAULT"
                | "ILLEGAL"
                | "INTERRUPT"
                | "NUMERICAL"
                | "OTHER_FAULT"
                | "BAD_COMMAND"
                | "Subprocess aborted"
                | "Subprocess killed"
                | "Subprocess terminated"
                | "Bus error"
        ) {
            if name.is_some() || entry[..i].trim().is_empty() {
                return None;
            }
            name = Some(&entry[..i]);
        }
    }
    name
}

fn ctest(lines: &[&str]) -> Option<Runs> {
    let mut out = Runs::default();
    let mut found = false;
    let mut names_ok = true;
    let mut lines = lines.iter().copied().peekable();
    while let Some(line) = lines.next() {
        if let Some((ran, broken)) = ctest_count(line.trim_end()) {
            // Counts must balance in each run, even if a second run has an extra name.
            names_ok &= out.complete();
            out.passed = out.passed.checked_add(ran - broken)?;
            out.broken = out.broken.checked_add(broken)?;
            found = true;
            continue;
        }
        let failures = match line {
            "The following tests did not run:" if found => false,
            "The following tests FAILED:" if found => true,
            _ => continue,
        };
        while let Some((n, entry)) = lines.peek().and_then(|l| l.trim_start().split_once(" - ")) {
            if n.parse::<u32>().is_err() {
                break;
            }
            if failures {
                match ctest_name(entry) {
                    Some(name) => out.failed.push(name.to_string()),
                    None => names_ok = false,
                }
            } else if entry.ends_with(" (Skipped)") {
                // CTest includes skipped tests among the passes. Disabled tests are outside ran.
                out.passed = out.passed.checked_sub(1)?;
                out.skipped = out.skipped.checked_add(1)?;
            }
            lines.next();
        }
    }
    if !names_ok {
        out.failed.clear();
    }
    found.then_some(out)
}

fn rspec(lines: &[&str]) -> Option<Runs> {
    let sum = re!(
        r"^(\d+) examples?, (\d+) failures?(?:, (\d+) pending)?(?:, (\d+) errors? occurred outside of examples)?$"
    );
    let [ran, failures, skipped, outside] = total(sum, lines)?;
    let passed = failures.checked_add(skipped).and_then(|n| ran.checked_sub(n))?;
    let broken = failures.saturating_add(outside);
    let item = re!(r#"^rspec ('[^']+'|"[^"]+"|\S+(?:\\ \S+)*) # (\S.*)$"#);
    // Two files can describe the same thing in the same words. The line in the file moves too easily.
    let file = re!(r"^.*?\.rb");
    let (mut failed, mut places, mut which) = (vec![], vec![], vec![]);
    let (mut in_failed, mut listed) = (false, false);
    for &l in lines {
        if l == "Failed examples:" {
            (in_failed, listed) = (true, false);
        } else if in_failed {
            if let Some(c) = item.captures(l) {
                failed.push(c[2].trim_end().to_string());
                let at = c[1].trim_matches(['\'', '"']);
                let at = file.find(at).map_or(at, |f| f.as_str()).to_string();
                which.push((c[2].trim_end().to_string(), at.clone()));
                if !places.contains(&at) {
                    places.push(at);
                }
                listed = true;
            } else if !(l.is_empty() && !listed) {
                in_failed = false;
            }
        }
    }
    Some(Runs { passed, skipped, broken, failed, places, which })
}

fn crystal(lines: &[&str]) -> Option<Runs> {
    let sum = re!(r"^(\d+) examples?, (\d+) failures?, (\d+) errors?(?:, (\d+) pending)?$");
    let [ran, failures, errors, skipped] = total(sum, lines)?;
    let broken = failures.checked_add(errors)?;
    let passed = broken.checked_add(skipped).and_then(|n| ran.checked_sub(n))?;
    let item = re!(r"^crystal spec (.+?\.cr):\d+ # (\S.*)$");
    let (mut failed, mut places, mut which) = (vec![], vec![], vec![]);
    let (mut in_failed, mut listed) = (false, false);
    for &l in lines {
        if l == "Failed examples:" {
            (in_failed, listed) = (true, false);
        } else if in_failed {
            if let Some(c) = item.captures(l) {
                failed.push(c[2].trim_end().to_string());
                let at = c[1].to_string();
                which.push((c[2].trim_end().to_string(), at.clone()));
                if !places.contains(&at) {
                    places.push(at);
                }
                listed = true;
            } else if !l.is_empty() || listed {
                in_failed = false;
            }
        }
    }
    Some(Runs { passed, skipped, broken, failed, places, which })
}

/// ```text
/// test/cart.test.js:
/// (fail) cart > prices > adds [0.43ms]
///
///  1 pass
///  1 skip
///  1 todo
///  4 fail
/// Ran 7 tests across 2 files. [12.00ms]
/// ```
fn bun(lines: &[&str]) -> Option<Runs> {
    let file_re = re!(r"^(\S.*\.[mc]?[jt]sx?):$");
    let fail_re = re!(r"^\(fail\) (.+?) \[\d[\d.]*(?:m?s|us|µs)\]$");
    let pass_re = re!(r"^ (\d+) pass$");
    let skip_re = re!(r"^ (\d+) skip$");
    let todo_re = re!(r"^ (\d+) todo$");
    let fail_sum_re = re!(r"^ (\d+) fail$");
    let error_re = re!(r"^ (\d+) errors?$");
    let ran_re = re!(r"^Ran \d+ tests? across \d+ files?\.(?: \[\d[\d.]*(?:m?s|us|µs)\])?$");
    let mut out = Runs::default();
    let (mut found, mut names_ok) = (false, true);
    let (mut file, mut here) = (None::<&str>, vec![]);
    for (i, &l) in lines.iter().enumerate() {
        let after_blank = i == 0 || lines[i - 1].is_empty();
        let header = l.strip_prefix("::group::").unwrap_or(l);
        if after_blank && let Some(c) = file_re.captures(header).filter(|_| !header.contains("://")) {
            file = Some(c.get(1)?.as_str());
        } else if let Some(c) = fail_re.captures(l) {
            match file {
                Some(f) => here.push(format!("{f} > {}", &c[1])),
                None => names_ok = false,
            }
        } else if ran_re.is_match(l) {
            let (mut passed, mut skipped, mut broken, mut errors) = (None, 0u32, None, 0u32);
            for &prev in lines[..i].iter().rev() {
                if prev.is_empty() || ran_re.is_match(prev) {
                    break;
                } else if let Some([n]) = numbers::<1>(pass_re, prev) {
                    passed = Some(n);
                } else if let Some([n]) = numbers::<1>(skip_re, prev) {
                    skipped = skipped.saturating_add(n);
                } else if let Some([n]) = numbers::<1>(todo_re, prev) {
                    skipped = skipped.saturating_add(n);
                } else if let Some([n]) = numbers::<1>(fail_sum_re, prev) {
                    broken = Some(n);
                } else if let Some([n]) = numbers::<1>(error_re, prev) {
                    errors = errors.saturating_add(n);
                }
            }
            if let (Some(passed), Some(broken)) = (passed, broken) {
                found = true;
                out.passed = out.passed.saturating_add(passed);
                out.skipped = out.skipped.saturating_add(skipped);
                out.broken = out.broken.saturating_add(broken);
                names_ok &= errors == 0 && here.len() == broken as usize;
                out.failed.append(&mut here);
                file = None;
            }
        }
    }
    if !names_ok {
        out.failed.clear();
    }
    found.then_some(out)
}

/// ```text
/// 00:00 +2 ~1 -2: Some tests failed.
///
/// Failing tests:
///   test/cart_test.dart: cart adds
///   test/shop_test.dart: fails twice
/// ```
fn dart(lines: &[&str]) -> Option<Runs> {
    let sum = re!(
        r"^(?:\d{2,}:\d{2} )?\+(\d+)(?: ~(\d+))?(?: -(\d+))?: (Some tests failed\.|All tests passed!|All tests skipped\.)$"
    );
    let mut out = Runs::default();
    let (mut found, mut names_ok) = (false, true);
    let mut i = 0;
    while i < lines.len() {
        let Some(c) = sum.captures(lines[i].trim_end()) else {
            i += 1;
            continue;
        };
        let passed: u32 = c[1].parse().ok()?;
        let skipped: u32 = c.get(2).map_or(Some(0), |m| m.as_str().parse().ok())?;
        let broken: u32 = c.get(3).map_or(Some(0), |m| m.as_str().parse().ok())?;
        let failed_run = &c[4] == "Some tests failed.";
        if !failed_run && broken > 0 {
            i += 1;
            continue;
        }
        found = true;
        out.passed = out.passed.saturating_add(passed);
        out.skipped = out.skipped.saturating_add(skipped);
        out.broken = out.broken.saturating_add(broken);
        i += 1;
        if !failed_run {
            continue;
        }
        while lines.get(i).is_some_and(|l| l.trim().is_empty()) {
            i += 1;
        }
        let mut here = vec![];
        if lines.get(i).is_some_and(|l| l.trim_end() == "Failing tests:") {
            i += 1;
            while let Some(entry) = lines.get(i).and_then(|l| l.strip_prefix("  ")) {
                i += 1;
                let Some((file, name)) = entry.split_once(": ") else {
                    names_ok = false;
                    continue;
                };
                let name = name.trim_end();
                let load_error = name.strip_prefix("loading ").is_some_and(|p| {
                    p == file || p.ends_with(&format!("/{file}")) || p.ends_with(&format!("\\{file}"))
                });
                if !file.ends_with(".dart")
                    || name.is_empty()
                    || load_error
                    || name.ends_with(" (did not complete)")
                {
                    names_ok = false;
                    continue;
                }
                here.push(format!("{file} > {name}"));
            }
        }
        names_ok &= broken > 0 && here.len() == broken as usize;
        out.failed.append(&mut here);
    }
    if !names_ok {
        out.failed.clear();
    }
    found.then_some(out)
}

/// Headings of Jest that are about no single test.
pub(super) fn is_jests_own(heading: &str) -> bool {
    let own = ["Console", "Test suite failed to run", "Cannot log after tests are done."];
    own.iter().any(|o| heading.starts_with(o))
}

/// Jest writes a test outside every `describe` like its own headings, such as `● Console`. `None` when
/// this is not Jest's output, and no names when they do not add up to what it counts. Two tests in one file
/// can share a name, and then it stands here twice.
pub(super) fn jest(text: &str) -> Option<Vec<String>> {
    let sum = re!(r"^Tests: +(?:(\d+) failed, )?(?:\d+ \w+, )*\d+ total$");
    // Only that `● ` with two spaces before it is a heading. Hints use another sign.
    let head = re!(r"^  ● (\S.*?) *$");
    let file = re!(r"^ ?FAIL +(\S.*?)(?: \([\d.]+ ?m?s[^()]*\))?$");
    let (mut out, mut here, mut at) = (vec![], Vec::<String>::new(), None);
    let (mut seen, mut whole, mut again) = (false, true, false);
    for l in text.lines() {
        if let Some([n]) = numbers::<1>(sum, l) {
            seen = true;
            let mut one_each: Vec<String> = vec![];
            for name in &here {
                if !one_each.contains(name) {
                    one_each.push(name.clone());
                }
            }
            // One test with two errors has two headings, so different names that add up are enough.
            if one_each.len() == n as usize {
                here = one_each;
            }
            whole &= here.len() == n as usize;
            out.append(&mut here);
            (at, again) = (None, false);
        } else if l == "Summary of all failing tests" {
            // With many files it lists all failures again at the end.
            again = true;
        } else if let Some(c) = file.captures(l) {
            at = Some(c[1].to_string());
        } else if let Some(c) = head.captures(l) {
            if is_jests_own(&c[1]) {
                continue;
            }
            let name = at.as_ref().map_or(c[1].to_string(), |f| format!("{f} › {}", &c[1]));
            if !again || !here.contains(&name) {
                here.push(name);
            }
        }
    }
    seen.then(|| if whole { out } else { vec![] })
}

#[cfg(test)]
mod tests {
    use crate::results::{Checked, read, without_root};

    // Lines of real runs. Where a project is named, it is one of the public projects that `touchdown ref`
    // was tried on in December 2026: some of their code was broken on purpose. The other samples are from
    // small tests of our own. Lines between these are left out.

    fn numbers(c: &Checked) -> [Option<u32>; 3] {
        [c.passed, c.broken, c.skipped]
    }

    #[track_caller]
    fn reads(text: &str, passed: u32, broken: u32, skipped: u32, names: &[&str]) -> Checked {
        let c = read(false, text);
        assert_eq!(c.failed, names, "{text}");
        assert_eq!(numbers(&c), [Some(passed), Some(broken), Some(skipped)], "{text}");
        c
    }

    /// With a line gone the names do not add up, and then none is given.
    #[track_caller]
    fn all_or_none(text: &str, line: &str) {
        assert!(text.contains(line) && !read(false, text).failed.is_empty(), "{line}");
        let c = read(false, &text.replacen(line, "", 1));
        assert!(c.failed.is_empty(), "{:?}", c.failed);
        assert_eq!(numbers(&c), numbers(&read(false, text)));
    }

    #[test]
    fn mocha() {
        // expressjs/express, two of its six failures.
        let text = "  1255 passing (2s)
  2 failing

  1) req
       .secure
         when X-Forwarded-Proto is missing
           should return false when http:
     Error: expected 'no' response body, got 'yes'
      at Context.<anonymous> (test/req.secure.js:18:10)
  ----
      at error (node_modules/supertest/lib/test.js:335:15)

  2) req
       .secure
         when X-Forwarded-Proto is present
           should return false when http:
     Error: expected 'no' response body, got 'yes'
      at Context.<anonymous> (test/req.secure.js:92:12)
";
        let names = [
            "req › .secure › when X-Forwarded-Proto is missing › should return false when http",
            "req › .secure › when X-Forwarded-Proto is present › should return false when http",
        ];
        reads(text, 1255, 2, 0, &names);
        all_or_none(text, "           should return false when http:\n");
        // Our own: a test outside every `describe`, a title that ends with `:`, and a hook.
        let text = "  1) no suite
  outer
    ✔ fine
    - later
    when user:
      2) works: always

  hooks
    3) \"before all\" hook for \"never\"


  1 passing (2ms)
  1 pending
  3 failing

  1) no suite:

      AssertionError [ERR_ASSERTION]: 1 == 2
      + expected - actual

      -1
      +2
      
      at Context.<anonymous> (m/a.js:2:29)

  2) outer
       when user:
         works: always:

      AssertionError [ERR_ASSERTION]: 1 == 2

  3) hooks
       \"before all\" hook for \"never\":
     Error: x
       deep: 
      at Context.<anonymous> (m/a.js:4:48)
";
        let names =
            ["no suite", "outer › when user: › works: always", "hooks › \"before all\" hook for \"never\""];
        reads(text, 1, 3, 1, &names);
        let c = read(true, "  1261 passing (2s)\n");
        assert_eq!((c.passed, c.broken), (Some(1261), None));
    }

    #[test]
    fn maven() {
        // apache/commons-cli, two of its classes.
        let text = "\
[ERROR] Tests run: 5, Failures: 0, Errors: 1, Skipped: 0, Time elapsed: 0.033 s <<< FAILURE! -- in org.apache.commons.cli.ApplicationTest
[ERROR] org.apache.commons.cli.ApplicationTest.testLs -- Time elapsed: 0.005 s <<< ERROR!
[ERROR] Tests run: 2, Failures: 1, Errors: 0, Skipped: 0, Time elapsed: 0.009 s <<< FAILURE! -- in org.apache.commons.cli.bug.BugCLI252Test
[ERROR] org.apache.commons.cli.bug.BugCLI252Test.testAmbiquousOptionName -- Time elapsed: 0.006 s <<< FAILURE!
[ERROR] Tests run: 977, Failures: 1, Errors: 1, Skipped: 61
";
        let names = [
            "org.apache.commons.cli.ApplicationTest.testLs",
            "org.apache.commons.cli.bug.BugCLI252Test.testAmbiquousOptionName",
        ];
        reads(text, 914, 2, 61, &names);
        all_or_none(
            text,
            "[ERROR] org.apache.commons.cli.ApplicationTest.testLs -- Time elapsed: 0.005 s <<< ERROR!\n",
        );
    }

    #[test]
    fn gradle() {
        // hamcrest/JavaHamcrest.
        let text = "\
> Task :hamcrest:test FAILED

CombinableTest > bothDescribesItself FAILED
    org.junit.ComparisonFailure: Expected description expected:<([not <3> and no]t <4>)>
        at org.junit.Assert.assertEquals(Assert.java:117)

IsNotTest > usesDescriptionOfNegatedMatcherWithPrefix FAILED

466 tests completed, 2 failed

BUILD FAILED in 7s
";
        let names =
            ["CombinableTest > bothDescribesItself", "IsNotTest > usesDescriptionOfNegatedMatcherWithPrefix"];
        reads(text, 464, 2, 0, &names);
        all_or_none(text, "CombinableTest > bothDescribesItself FAILED\n");
    }

    #[test]
    fn prove() {
        // TAP::Harness 3.48, Perl 5.40.1. Only the outer test of a subtest counts.
        let text = "
#   Failed test 'adds'
#   at t/cart.t line 2.
    #   Failed test 'rounds up'
    #   at t/cart.t line 6.
#   Failed test 'prices'
#   at t/cart.t line 7.
#   Failed test 'it's the same list'
#   at t/cart.t line 8.
t/ok.t .... ok
#   Failed test 'adds'
#   at t/shop.t line 1.
Test Summary Report
-------------------
t/cart.t (Wstat: 768 (exited 3) Tests: 4 Failed: 3)
  Failed tests:  1, 3-4
t/shop.t (Wstat: 256 (exited 1) Tests: 2 Failed: 1)
  Failed test:  1
Files=3, Tests=7,  0 wallclock secs
Result: FAIL
";
        let names =
            ["t/cart.t > adds", "t/cart.t > prices", "t/cart.t > it's the same list", "t/shop.t > adds"];
        reads(text, 3, 4, 0, &names);
        // Older versions omit the parenthesised exit status.
        reads(&text.replace(" (exited 3)", "").replace(" (exited 1)", ""), 3, 4, 0, &names);
        all_or_none(text, "#   at t/cart.t line 7.\n");
        // The grand total is right, but the failures belong to the wrong files.
        reads(&text.replace("at t/shop.t", "at t/cart.t"), 3, 4, 0, &[]);
        let unnamed = text.replace("'prices'\n#   at t/cart.t line 7.", "at t/cart.t line 7.");
        reads(&unnamed, 3, 4, 0, &[]);
        let broken = "
t/broken.t (Wstat: 65280 (exited 255) Tests: 1 Failed: 0)
  Parse errors: Bad plan.  You planned 2 tests but ran 1.
Files=4, Tests=8,  0 wallclock secs";
        reads(&text.replace("Files=3, Tests=7,  0 wallclock secs", broken), 4, 4, 0, &[]);

        // A file can also fail after its last test, without a parse error.
        let late = "
t/late.t (Wstat: 768 (exited 3) Tests: 2 Failed: 0)
  Non-zero exit status: 3
Files=4, Tests=9,  0 wallclock secs";
        reads(&text.replace("Files=3, Tests=7,  0 wallclock secs", late), 5, 4, 0, &[]);
        reads(&text.replace("Wstat: 256 (exited 1)", "Wstat: 65280 (exited 255)"), 3, 4, 0, &[]);

        let pass = "t/ok.t .. ok\nAll tests successful.\nFiles=1, Tests=1,  0 wallclock secs\nResult: PASS";
        reads(pass, 1, 0, 0, &[]);
        // Verbose TAP already has its own reader.
        for verbose in [format!("not ok 1 - adds\n{text}"), format!("ok 1 - works\n{pass}")] {
            assert!(super::prove(&verbose.lines().collect::<Vec<_>>()).is_none());
        }
    }

    #[test]
    fn minitest() {
        // rack/rack: a test that was skipped stands in the same list.
        let text = "
  1) Skipped:
RackRequestTest::TestProxyRequest#test_0001_copies the env when duping [test/spec_request.rb:19]:
delegate requests don't dup environments

  2) Failure:
Rack::Utils#test_0020_build query strings correctly [test/spec_utils.rb:297]:
--- expected
+++ actual

1177 runs, 5046 assertions, 1 failures, 0 errors, 2 skips
";
        reads(text, 1174, 1, 2, &["Rack::Utils#build query strings correctly"]);
        all_or_none(text, "Rack::Utils#test_0020_build query strings correctly [test/spec_utils.rb:297]:\n");
        // ruby-i18n/i18n, one of its four failures.
        let text = "
  1) Failure:
I18nBackendSimpleTest#test_simple_store_translations:_deep_merges_with_existing_translations [test/backend/simple_test.rb:135]:
--- expected

1607 runs, 2672 assertions, 1 failures, 0 errors, 0 skips
";
        let name =
            "I18nBackendSimpleTest#test_simple_store_translations:_deep_merges_with_existing_translations";
        reads(text, 1606, 1, 0, &[name]);
    }

    #[test]
    fn test_unit() {
        // test-unit 3.6.1 (gem), a small project of ours with one test of each kind, run as
        // `ruby .pr-go/sample/test/cart_test.rb`. The paths are as ruby printed them.
        let text = r#"Loaded suite .pr-go/sample/test/cart_test
Started
F
===============================================================================
Failure: test: says it in words(CartTest): no.
.pr-go/sample/test/cart_test.rb:5:in `block in <class:CartTest>'
     2:
     3: class CartTest < Test::Unit::TestCase
     4:   test "says it in words" do
  => 5:     flunk("no")
     6:   end
     7:
     8:   data("one", 1)
===============================================================================
F
===============================================================================
Failure: test_data[two](CartTest)
.pr-go/sample/test/cart_test.rb:11:in `test_data'
      8:   data("one", 1)
      9:   data("two", 2)
     10:   def test_data(n)
  => 11:     assert_equal(1, n)
     12:   end
     13:
     14:   def test_later
<1> expected but was
<2>
===============================================================================
P
===============================================================================
Pending: test_later(CartTest): later
.pr-go/sample/test/cart_test.rb:15:in `test_later'
     12:   end
     13:
     14:   def test_later
  => 15:     pend("later") do
     16:       flunk
     17:     end
     18:   end
===============================================================================
O
===============================================================================
Omission: not here [test_left(CartTest)]
.pr-go/sample/test/cart_test.rb:21:in `test_left'
===============================================================================
E
===============================================================================
Error: test_raises(CartTest): RuntimeError: no
.pr-go/sample/test/cart_test.rb:25:in `test_raises'
     22:   end
     23:
     24:   def test_raises
  => 25:     raise "no"
     26:   end
     27:
     28:   def test_adds
===============================================================================
F
===============================================================================
Failure: test_total(Shop::PriceTest):
  <true> expected but was
  <false>
.pr-go/sample/test/cart_test.rb:36:in `test_total'
     33: module Shop
     34:   class PriceTest < Test::Unit::TestCase
     35:     def test_total
  => 36:       assert_true(false)
     37:     end
     38:   end
     39: end
===============================================================================
Finished in 0.01245257 seconds.
-------------------------------------------------------------------------------
8 tests, 6 assertions, 3 failures, 1 errors, 1 pendings, 1 omissions, 0 notifications
42.8571% passed
-------------------------------------------------------------------------------
"#;
        let names = [
            "test: says it in words(CartTest)",
            "test_data[two](CartTest)",
            "test_raises(CartTest)",
            "test_total(Shop::PriceTest)",
        ];
        reads(text, 2, 4, 2, &names);
        // A line of the project that begins with `Failure:` and has no line of `=` above it is no test.
        reads(&text.replacen("<2>\n", "<2>\nFailure: fake(Other)\n", 1), 2, 4, 2, &names);
        all_or_none(text, "Error: test_raises(CartTest): RuntimeError: no\n");
        // All passed: nothing is named, and the counts are read.
        let pass = "Loaded suite x
Started
..

Finished in 0.001 seconds.
-------------------------------------------------------------------------------
2 tests, 2 assertions, 0 failures, 0 errors, 0 pendings, 0 omissions, 0 notifications
100% passed
";
        assert_eq!(numbers(&read(true, pass)), [Some(2), None, Some(0)]);
        // A name can hold `(nil)`, which is not a class: the name is cut only before the class `(CartTest)`.
        let cut = "Started
F
===============================================================================
Failure: test: returns (nil): when empty(CartTest)
.x.rb:1:in `t'
===============================================================================
F
===============================================================================
Failure: test: returns (nil): when full(CartTest)
.x.rb:2:in `t'
===============================================================================
2 tests, 2 assertions, 2 failures, 0 errors, 0 pendings, 0 omissions, 0 notifications
";
        reads(
            cut,
            0,
            2,
            0,
            &["test: returns (nil): when empty(CartTest)", "test: returns (nil): when full(CartTest)"],
        );
        // Two places could be the class, so the name is not clear and none is given.
        let unclear = "Started
E
===============================================================================
Error: test: f(x)(CartTest): RuntimeError: bad (Baz): x
.x.rb:1:in `t'
===============================================================================
1 tests, 0 assertions, 0 failures, 1 errors, 0 pendings, 0 omissions, 0 notifications
";
        assert!(read(false, unclear).failed.is_empty());
    }

    #[test]
    fn xctest() {
        // apple/swift-algorithms on Linux. It counts 5 failures in 2 tests.
        let text = "\
Test Suite 'SortedPrefixTests' started at 2026-12-28 00:22:27.804
Test Case 'SortedPrefixTests.testMinCount' started at 2026-12-28 00:22:27.811
Test Case 'SortedPrefixTests.testMinCount' passed (0.0 seconds)
Test Case 'SortedPrefixTests.testMinCountWithHugeInput' failed (0.007 seconds)
Test Case 'SortedPrefixTests.testMinMaxSequences' failed (0.0 seconds)
Test Suite 'SortedPrefixTests' failed at 2026-12-28 00:22:27.820
\t Executed 3 tests, with 5 failures (0 unexpected) in 0.016 (0.016) seconds
Test Suite 'All tests' failed at 2026-12-28 00:22:28.266
\t Executed 3 tests, with 5 failures (0 unexpected) in 4.098 (4.098) seconds
◇ Test run started.
✔ Test run with 0 tests in 0 suites passed after 0.001 seconds.
";
        let names = ["SortedPrefixTests.testMinCountWithHugeInput", "SortedPrefixTests.testMinMaxSequences"];
        reads(text, 1, 2, 0, &names);
        all_or_none(text, "Test Case 'SortedPrefixTests.testMinMaxSequences' failed (0.0 seconds)\n");
        // The same project after a crash: only the other tool says a number, and it has no tests here.
        let crash = "error: Process 'SwiftAlgorithmsTests-test-runner' exited with unexpected signal code 4
◇ Test run started.
✔ Test run with 0 tests in 0 suites passed after 0.001 seconds.
";
        assert_eq!(numbers(&read(false, crash)), [None; 3]);
        // On a Mac the names look like this. Not from a run: the Mac at hand has no XCTest.
        let mac = "\
Test Case '-[ShopTests.LoginTests testMail]' failed (0.102 seconds).
Test Suite 'All tests' failed at 2026-12-28 00:22:28.266.
\t Executed 1 test, with 1 failure (0 unexpected) in 0.102 (0.103) seconds
";
        reads(mac, 0, 1, 0, &["ShopTests.LoginTests.testMail"]);
    }

    #[test]
    fn swift_testing() {
        // Our own, on a Mac. `same()` is in two suites, and the output does not say which is which.
        let text = "\
➜ Test off() skipped.
✘ Test same() recorded an issue at A.swift:4:23: Expectation failed: one() == 2
✘ Test many(x:) recorded an issue with 1 argument x → 3 at A.swift:12:49: Expectation failed: x == 2
✘ Test \"a name (odd)\" recorded an issue at A.swift:11:38: Expectation failed: one() == 5
✘ Test same() recorded an issue at A.swift:8:23: Expectation failed: one() == 2
━ Test known() passed after 0.001 seconds with 1 known issue.
✘ Test same() failed after 0.001 seconds with 1 issue.
✔ Test fine() passed after 0.001 seconds.
✘ Test \"a name (odd)\" failed after 0.001 seconds with 1 issue.
✘ Suite Beta failed after 0.001 seconds with 1 issue.
✘ Test same() failed after 0.001 seconds with 2 issues.
✘ Test many(x:) with 3 test cases failed after 0.001 seconds with 2 issues.
✘ Test run with 7 tests in 2 suites failed after 0.001 seconds with 8 issues (including 1 known issue).
";
        let c = reads(text, 2, 4, 1, &["same()", "\"a name (odd)\"", "same() (time 2)", "many(x:)"]);
        assert_eq!(c.places, ["A.swift"]);
        all_or_none(text, "✘ Test \"a name (odd)\" failed after 0.001 seconds with 1 issue.\n");
        // One of the two passed. Nobody can tell which.
        let text = text.replace(
            "✘ Test same() failed after 0.001 seconds with 1",
            "✔ Test same() passed after 0.001 seconds with 1",
        );
        assert_eq!((read(false, &text).failed.len(), read(false, &text).broken), (0, Some(3)));
    }

    #[test]
    fn ava() {
        // chalk/chalk, two of its three failures. All its test files were run.
        let text = "
  ✔ chalk › support automatic casting to string
  ✘ [fail]: chalk › support nesting underline styles
  ✘ [fail]: chalk › support nesting underline colors
  ─

  chalk › support nesting underline styles

  test/chalk.js:61

  Difference (- actual, + expected):

  chalk › support nesting underline colors

  test/chalk.js:66

  ─

  2 tests failed
";
        let names = ["chalk › support nesting underline styles", "chalk › support nesting underline colors"];
        reads(text, 1, 2, 0, &names);
        all_or_none(text, "  ✘ [fail]: chalk › support nesting underline styles\n");
        // Our own: the first list has the message right behind the name.
        let text = "
  - [skip] later
  ✔ fine
  ✘ [fail]: throws Error thrown in test
  ✘ [fail]: throws boom
  ✘ [fail]: message my message
  ✔ [expected fail] known
  ─

  throws

  Error thrown in test:

  throws boom

  a/a.test.mjs:4

  message

  a/a.test.mjs:5

  my message

  ─

  3 tests failed
  1 test skipped
  1 known failure
";
        reads(text, 1, 3, 2, &["throws", "throws boom", "message"]);
        // Cargo and others may print a line like its last one.
        assert_eq!(read(true, "  59 tests passed\n").passed, None);
    }

    #[test]
    fn dotnet() {
        // ardalis/GuardClauses, with xUnit: the same tests with two versions of .NET.
        let text = "
  Failed GuardClauses.UnitTests.GuardAgainstNegativeOrZero.ThrowsGivenZeroIntValue [6 ms]
  Error Message:
   Assert.Throws() Failure: No exception was thrown
Failed!  - Failed:     1, Passed:   929, Skipped:     0, Total:   930, Duration: 1 s - GuardClauses.UnitTests.dll (net11.0)
  Failed GuardClauses.UnitTests.GuardAgainstNegativeOrZero.ThrowsGivenZeroIntValue [< 1 ms]
Failed!  - Failed:     1, Passed:   929, Skipped:     0, Total:   930, Duration: 1 s - GuardClauses.UnitTests.dll (net10.0)
";
        let name = "GuardClauses.UnitTests.GuardAgainstNegativeOrZero.ThrowsGivenZeroIntValue";
        reads(text, 1858, 2, 0, &[name, &format!("{name} (time 2)")]);
        let c = read(false, text);
        assert!(c.failed.iter().all(|n| c.same_test(&c, n)), "{:?}", c.which);
        all_or_none(text, &format!("  Failed {name} [< 1 ms]\n"));
        // A line of the other program inside this one is no name.
        let mixed = text.replacen("  Failed G", "  Failed [xUnit.net 00:00:00.92]     A.B [FAIL]G", 1);
        let c = read(false, &mixed);
        assert!(c.failed.is_empty() && c.lost, "{:?}", c.failed);
        assert!(!read(false, text).lost);
        // Without its class, a name can stand for two tests.
        assert!(
            read(false, &text.replace("GuardClauses.UnitTests.GuardAgainstNegativeOrZero.", ""))
                .failed
                .is_empty()
        );
    }

    #[test]
    fn exunit() {
        // elixir-plug/plug, two of its 43 failures.
        let text = "
  1) doctest Plug.Router.Utils.normalize_method/1 (1) (Plug.Router.UtilsTest)
     test/plug/router/utils_test.exs:5
     Doctest failed

  2) test call/2 supports statuses as atoms (Plug.ErrorHandlerTest)
     test/plug/error_handler_test.exs:133
     ** (UndefinedFunctionError) function

Finished in 1.2 seconds (1.0s async, 0.2s sync)
79 doctests, 685 tests, 2 failures
";
        let names = [
            "doctest Plug.Router.Utils.normalize_method/1 (1) (Plug.Router.UtilsTest)",
            "test call/2 supports statuses as atoms (Plug.ErrorHandlerTest)",
        ];
        reads(text, 762, 2, 0, &names);
        all_or_none(text, "  2) test call/2 supports statuses as atoms (Plug.ErrorHandlerTest)\n");
        assert_eq!(numbers(&read(true, "3 doctests, 157 tests, 0 failures\n")), [Some(160), None, Some(0)]);
        // The numbers of a run where a setup failed, as Elixir 1.18 writes them.
        let c = read(false, "10 tests, 1 failure, 2 excluded, 3 invalid, 1 skipped\n");
        assert_eq!(numbers(&c), [Some(3), Some(4), Some(3)]);
    }

    #[test]
    fn jest_outside_a_describe() {
        // iamkun/dayjs. It lists all failures again at the end.
        let file = "FAIL test/plugin/timezone.test.js
  ● DST edge cases vs moment › parses the fall-back overlap the same way as moment

    expect(received).toBe(expected) // Object.is equality

  ● Console

    console.warn
      Deprecation warning: value provided is not in a recognized RFC2822 or ISO format.

FAIL test/utils.test.js
  ● PrettyUnit
";
        let text = format!(
            "{file}\nSummary of all failing tests\n{file}\nTests:       2 failed, 792 passed, 794 total\n"
        );
        let names = [
            "test/plugin/timezone.test.js › DST edge cases vs moment › parses the fall-back overlap the same way as moment",
            "test/utils.test.js › PrettyUnit",
        ];
        let c = read(false, &text);
        assert_eq!((&c.failed[..], c.places.len()), (&names.map(String::from)[..], 0));
        assert_eq!((c.passed, c.broken), (Some(792), Some(2)));
        // One that is not there could be the new one.
        assert!(read(false, &text.replace("  ● PrettyUnit\n", "")).failed.is_empty());
    }

    #[test]
    fn jest_with_two_tests_of_one_name() {
        let file = |names: &[&str]| {
            let heads: String = names.iter().map(|n| format!("  ● {n}\n\n    expect(x)\n\n")).collect();
            format!("FAIL ./shop.test.js\n{heads}")
        };
        let said = |first: &[&str], n: u32| {
            let (list, again) = (file(first), file(first));
            read(
                false,
                &format!("{list}Summary of all failing tests\n{again}\nTests:       {n} failed, 9 total\n"),
            )
        };
        let full = |names: &[&str]| -> Vec<String> {
            names.iter().map(|n| format!("./shop.test.js › {n}")).collect()
        };
        for names in [["adds", "adds", "other"], ["cart › adds", "cart › adds", "other"]] {
            let c = said(&names, 3);
            assert_eq!((c.failed, c.each), (full(&names[1..]), Some(full(&names))));
            // Which of them failed, the output does not say.
            assert!(c.which[&full(&names)[0]].is_empty());
        }
        // One test with two errors.
        let c = said(&["adds", "adds", "other"], 2);
        assert_eq!((c.failed, c.each), (full(&["adds", "other"]), Some(full(&["adds", "other"]))));
        // Something is missing, so no name is given.
        let c = said(&["adds", "adds", "other"], 4);
        assert_eq!((c.failed.len(), c.each), (0, None));
        // Vitest, Mocha and Node with two tests of one name.
        let c = read(
            false,
            " FAIL  a.test.js > adds\n FAIL  a.test.js > adds\nError: x\n\n      Tests  2 failed | 1 passed (3)\n",
        );
        assert_eq!((c.failed.len(), c.each.map(|e| e.len())), (1, Some(2)));
        let c = read(false, "  1 passing (2ms)\n  2 failing\n\n  1) adds:\n     x\n\n  2) adds:\n     x\n");
        assert_eq!((c.failed.len(), c.each.map(|e| e.len())), (2, Some(2)));
    }

    #[test]
    fn vitest() {
        // unjs/ufo: one name is the start of another, up to a `/`.
        let text = " FAIL  test/utilities.test.ts > isEqual > foo == /foo
 FAIL  test/utilities.test.ts > isEqual > foo == /foo/
      Tests  2 failed | 487 passed (489)
";
        let names = [
            "test/utilities.test.ts > isEqual > foo == /foo",
            "test/utilities.test.ts > isEqual > foo == /foo/",
        ];
        assert_eq!(read(false, text).failed, names);
        // pmndrs/zustand: pnpm runs four scripts at once, and Vitest names the project.
        let text = "$ pnpm run \"/^test:.*/\"
. test:format$ prettier . --list-different
. test:spec$ vitest run
. test:spec:  FAIL   zustand  tests/shallow.test.tsx > useShallow > does not cause stale closure issues
. test:format: Done
. test:spec:       Tests  1 failed | 295 passed (296)
";
        let c = read(false, text);
        assert_eq!(
            c.failed,
            ["zustand tests/shallow.test.tsx > useShallow > does not cause stale closure issues"]
        );
        assert_eq!((c.passed, c.broken, c.places.len()), (Some(295), Some(1), 0));
    }

    #[test]
    fn pytest_files_that_do_not_load() {
        // pallets/flask.
        let text = "\
E   ImportError: cannot import name 'notset' from '_pytest.monkeypatch'
=========================== short test summary info ============================
ERROR tests/test_cli.py
!!!!!!!!!!!!!!!!!!!! Interrupted: 1 error during collection !!!!!!!!!!!!!!!!!!!!
1 error in 0.18s
";
        let c = read(false, text);
        assert_eq!((c.failed, c.broken), (vec!["tests/test_cli.py".to_string()], Some(1)));
        // A line of a log is not a test.
        assert!(read(false, "ERROR tools/build.py - no\n1 failed in 0.1s\n").failed.is_empty());
    }

    #[test]
    fn phpunit() {
        let text = "\
PHPUnit 11.5.0 by Sebastian Bergmann and contributors.

There was 1 error:

1) App\\Tests\\CartTest::testLoadsCatalog
RuntimeException: catalog file missing

--

There were 2 failures:

1) App\\Tests\\CartTest::testAddsAnItem
Failed asserting that two strings are equal.
--- Expected
+++ Actual
@@ @@
--
-'two'
+'one'

2) Plain message line that is not a test name

2) App\\Tests\\CartTest::testRemovesAnItem with data set #0
Failed asserting that 1 matches expected 0.

--

There was 1 risky test:

1) App\\Tests\\CartTest::testRisky
This test did not perform any assertions

There was 1 incomplete test:

1) App\\Tests\\CartTest::testIncomplete
Not implemented yet.

There was 1 skipped test:

1) App\\Tests\\CartTest::testSkipped
Needs database.

ERRORS!
Tests: 9, Assertions: 12, Errors: 1, Failures: 2, Risky: 1, Skipped: 1, Incomplete: 1.
";
        let names = [
            "App\\Tests\\CartTest::testLoadsCatalog",
            "App\\Tests\\CartTest::testAddsAnItem",
            "App\\Tests\\CartTest::testRemovesAnItem with data set #0",
        ];
        reads(text, 4, 3, 2, &names);
        all_or_none(text, "2) App\\Tests\\CartTest::testRemovesAnItem with data set #0\n");

        let set = |s: &str| {
            let head = "There was 1 failure:\n\n1) CartTest::testPays with data set ";
            let c =
                read(false, &format!("{head}{s}\nNo.\n\nFAILURES!\nTests: 5, Assertions: 7, Failures: 1.\n"));
            c.failed.join("|")
        };
        assert_eq!(set("#0 (1735460000)"), "CartTest::testPays with data set #0");
        assert_eq!(set("\"two (2) items\" ('a', 2)"), "CartTest::testPays with data set \"two (2) items\"");

        // All passing.
        let ok = read(true, "PHPUnit 11.5.0\n\nOK (5 tests, 7 assertions)\n");
        assert_eq!((ok.failed.len(), numbers(&ok)), (0, [Some(5), None, Some(0)]));

        // Passing with skipped/incomplete tests.
        let partial = read(
            true,
            "OK, but incomplete, skipped, or risky tests!\nTests: 5, Assertions: 7, Skipped: 2, Incomplete: 1.\n",
        );
        assert_eq!((partial.failed.len(), numbers(&partial)), (0, [Some(2), None, Some(3)]));

        // Class setup error where Tests: 0 < Errors: 1.
        let setup_err = "\
There was 1 error:

1) App\\Tests\\DbTest::setUpBeforeClass
RuntimeException: cannot connect

ERRORS!
Tests: 0, Assertions: 0, Errors: 1.
";
        reads(setup_err, 0, 1, 0, &["App\\Tests\\DbTest::setUpBeforeClass"]);
    }

    #[test]
    fn ctest() {
        // CTest 3.28.3, --output-on-failure. The failing program itself prints a Cargo summary.
        let text = "Test project /work/build
    Start 2: sums (large)
2/5 Test #2: sums (large) .....................***Failed  Error regular expression found in output. Regex=[FAILED]  0.01 sec
test result: FAILED. 91 passed; 8 failed; 7 ignored; 0 measured

50% tests passed, 2 tests failed out of 4

Label Time Summary:
math    =   0.01 sec*proc (1 test)
slow    =   0.01 sec*proc (1 test)

Total Test time (real) =   0.04 sec

The following tests did not run:
\t  4 - optional (Skipped)
\t  5 - disabled (Disabled)

The following tests FAILED:
\t  2 - sums (large) (Failed)
\t  3 - subtracts (Failed)
Errors while running CTest
";
        let names = ["sums (large)", "subtracts"];
        let c = reads(text, 1, 2, 1, &names);
        assert_eq!(c.each, Some(c.failed));
        all_or_none(text, "\t  3 - subtracts (Failed)\n");
        let ok =
            read(true, "100% tests passed, 0 tests failed out of 1\n\nTotal Test time (real) =   0.01 sec\n");
        assert_eq!(numbers(&ok), [Some(1), None, Some(0)]);
        let skip = "100% tests passed, 0 tests failed out of 2

Total Test time (real) =   0.02 sec

The following tests did not run:
\t  4 - optional (Skipped)
\t  5 - disabled (Disabled)
";
        assert_eq!(numbers(&read(true, skip)), [Some(1), None, Some(1)]);
        // CTest 4.5.2 on the same project, with labels in the list and the shorter success line.
        let labels = text
            .replace("sums (large) (Failed)", "sums (large) (Failed)                             math slow");
        reads(&labels, 1, 2, 1, &names);
        assert_eq!(numbers(&read(true, "100% tests passed out of 1")), [Some(1), None, Some(0)]);
    }

    #[test]
    fn ctest_labels_and_missing_names() {
        let text = "25% tests passed, 3 tests failed out of 4
The following tests FAILED:
\t307 - sum (large) (Timeout)   math slow
\t  2 - worker - setup (Not Run)
\t  4 - parser (SEGFAULT) cli
";
        reads(text, 1, 3, 0, &["sum (large)", "worker - setup", "parser"]);
        reads(&text.replace("math slow", "math (Failed)"), 1, 3, 0, &[]);
        reads(&text.replace("SEGFAULT", "unexpected"), 1, 3, 0, &[]);
        let missing = text.replace("\t  2 - worker - setup (Not Run)\n", "");
        let extra = format!("{text}\t  5 - other (Failed)\n");
        reads(&(missing + &extra), 2, 6, 0, &[]);
    }

    #[test]
    fn ctest_keeps_surrounding_checks() {
        let text = "100% tests passed out of 3
Test project /work/build
test result: FAILED. 91 passed; 8 failed; 7 ignored; 0 measured
100% tests passed out of 2
Total Test time (real) = 0.01 sec
100% tests passed out of 7
";
        assert_eq!(numbers(&read(true, text)), [Some(12), None, Some(0)]);
    }

    #[test]
    fn rspec() {
        let text = "\
Failures:

  1) Cart adds an item
     Failure/Error: expect(cart.count).to eq(1)

  2) Cart removes an item
     Failure/Error: expect(cart.count).to eq(0)

Finished in 0.04 seconds (files took 0.21 seconds to load)
9 examples, 2 failures, 1 pending

Failed examples:

rspec ./spec/cart_spec.rb:12 # Cart adds an item
rspec './spec/cart_spec.rb[1:2:1]' # Cart removes an item

rspec ./spec/ignored_spec.rb:9 # Outside the failed list
";
        let names = ["Cart adds an item", "Cart removes an item"];
        assert_eq!(reads(text, 6, 2, 1, &names).places, ["./spec/cart_spec.rb"]);
        all_or_none(text, "rspec './spec/cart_spec.rb[1:2:1]' # Cart removes an item\n");

        // All passing.
        let ok = read(true, "Finished in 0.01 seconds\n5 examples, 0 failures\n");
        assert_eq!((ok.failed.len(), numbers(&ok)), (0, [Some(5), None, Some(0)]));

        // Errors outside examples have no names, so they raise `broken` and withhold names.
        reads("0 examples, 0 failures, 1 error occurred outside of examples\n", 0, 1, 0, &[]);
        let mixed = "\
5 examples, 1 failure, 1 error occurred outside of examples

Failed examples:

rspec ./spec/cart_spec.rb:12 # Cart adds an item
";
        reads(mixed, 4, 2, 0, &[]);
    }

    #[test]
    fn crystal() {
        // Crystal 1.22.3, a small project with one spec of each kind.
        let text = "\
Finished in 131 microseconds
5 examples, 1 failures, 1 errors, 1 pending

Failed examples:

crystal spec spec/cart_spec.cr:3 # Cart adds an item
crystal spec spec/cart_spec.cr:7 # Cart empties
";
        let names = ["Cart adds an item", "Cart empties"];
        let c = reads(text, 2, 2, 1, &names);
        assert_eq!(c.places, ["spec/cart_spec.cr"]);
        all_or_none(text, "crystal spec spec/cart_spec.cr:7 # Cart empties\n");

        let ok = read(true, "Finished in 94 microseconds\n2 examples, 0 failures, 0 errors, 0 pending\n");
        assert_eq!((ok.failed.len(), numbers(&ok)), (0, [Some(2), None, Some(0)]));
    }

    #[test]
    fn bun() {
        // Bun 1.2.14, a small project with two files, nested describes, timeout, skip and todo.
        let text = "\
bun test v1.2.14 (6a363a38)

test/shop.test.js:
1 | import { test, expect } from \"bun:test\";
2 | test(\"adds\", () => {
3 |   expect(1).toBe(2);
                ^
error: expect(received).toBe(expected)

Expected: 2
Received: 1

      at <anonymous> (test/shop.test.js:3:13)
(fail) adds [5.08ms]
error: Test \"slow\" timed out after 24ms
(fail) slow [25.15ms]
  ^ this test timed out after 50ms.

test/cart.test.js:
(fail) plain project message without timing
(fail) adds [1.43ms]
(fail) cart > prices > adds [0.43ms]
(fail) cart > each 1 [0.10ms]
(pass) cart > ok [0.04ms]
(skip) cart > skipped
(todo) cart > later

 1 pass
 1 skip
 1 todo
 5 fail
 4 expect() calls
Ran 8 tests across 2 files. [167.00ms]
";
        let names = [
            "test/shop.test.js > adds",
            "test/shop.test.js > slow",
            "test/cart.test.js > adds",
            "test/cart.test.js > cart > prices > adds",
            "test/cart.test.js > cart > each 1",
        ];
        reads(text, 1, 5, 2, &names);
        all_or_none(text, "(fail) cart > each 1 [0.10ms]\n");
        all_or_none(text, "test/shop.test.js:\n");

        // Brackets in a test name keep everything before the trailing timing suffix.
        let brackets = "\
bun test v1.2.14 (6a363a38)

test/edge.test.js:
(fail) [suite] > parses [1, 2] [0.68ms]
(fail) [suite] > has [0.5ms] in name [0.10ms]

 0 pass
 2 fail
 2 expect() calls
Ran 2 tests across 1 files. [23.00ms]
";
        reads(
            brackets,
            0,
            2,
            0,
            &[
                "test/edge.test.js > [suite] > parses [1, 2]",
                "test/edge.test.js > [suite] > has [0.5ms] in name",
            ],
        );

        // Two failing tests with the same name in one file are both kept.
        let same_file = "\
test/dup.test.js:
(fail) dup [0.12ms]
(fail) dup [0.08ms]

 0 pass
 2 fail
Ran 2 tests across 1 files. [10.00ms]
";
        reads(same_file, 0, 2, 0, &["test/dup.test.js > dup", "test/dup.test.js > dup (time 2)"]);

        // Project stdout matching `(fail) ... [0.10ms]` makes the count mismatch, so no names are given.
        let noisy =
            text.replace("(fail) plain project message without timing", "(fail) fake log line [0.10ms]");
        reads(&noisy, 1, 5, 2, &[]);

        // All passing, with and without skipped tests.
        let ok = read(
            true,
            "bun test v1.2.14 (6a363a38)\n\ntest/ok.test.js:\n(pass) fine [0.07ms]\n(skip) later\n\n 1 pass\n 1 skip\n 0 fail\n 1 expect() calls\nRan 2 tests across 1 files. [21.00ms]\n",
        );
        assert_eq!((ok.failed.len(), numbers(&ok)), (0, [Some(1), None, Some(1)]));
        let ok_plain = read(
            true,
            "bun test v1.2.14 (6a363a38)\n\na.test.ts:\n(pass) single [0.12ms]\n\n 1 pass\n 0 fail\n 1 expect() calls\nRan 1 tests across 1 files. [22.00ms]\n",
        );
        assert_eq!((ok_plain.failed.len(), numbers(&ok_plain)), (0, [Some(1), None, Some(0)]));

        // A file that fails to load counts under `fail` with `1 error` and no `(fail)` line.
        let load_err = "\
bun test v1.2.14 (6a363a38)

test/bad.test.js:

# Unhandled error between tests
-------------------------------
error: Cannot find module './nope.js' from 'test/bad.test.js'
-------------------------------


 0 pass
 1 fail
 1 error
Ran 1 tests across 1 files. [22.00ms]
";
        reads(load_err, 0, 1, 0, &[]);

        let mixed_err = "\
bun test v1.2.14 (6a363a38)

test/a.test.js:
(fail) fails [0.59ms]

test/b.test.js:

# Unhandled error between tests
-------------------------------
error: Cannot find module './nope.js' from 'test/b.test.js'
-------------------------------


 0 pass
 2 fail
 1 error
 1 expect() calls
Ran 2 tests across 2 files. [25.00ms]
";
        reads(mixed_err, 0, 2, 0, &[]);

        // Spaces in the file path, and project output like `config.js:` without a blank line before it.
        let spaces_and_noise = "\
bun test v1.2.14 (6a363a38)

test/a.test.js:
config.js:
(fail) one [0.10ms]

test/my cart.test.js:
(fail) adds [0.10ms]

 0 pass
 2 fail
Ran 2 tests across 2 files. [12.00ms]
";
        reads(spaces_and_noise, 0, 2, 0, &["test/a.test.js > one", "test/my cart.test.js > adds"]);

        // `GITHUB_ACTIONS=true` wraps each file in `::group::<file>:` / `::endgroup::`, and snapshots
        // or filters add extra lines to the summary block.
        let gha_and_summary = "\
bun test v1.2.14 (6a363a38)

::group::test/my cart.test.js:
(fail) adds [2.16ms]
(pass) other [0.05ms]

::endgroup::

::group::test/snap.test.ts:
(fail) matches [1.20ms]

::endgroup::

 1 pass
 2 fail
 2 snapshots, 4 expect() calls
 snapshots: 1 failed
 3 filtered out
Ran 3 tests across 2 files. [25.00ms]
";
        reads(gha_and_summary, 1, 2, 0, &["test/my cart.test.js > adds", "test/snap.test.ts > matches"]);
    }

    #[test]
    fn dart() {
        // Dart 3.14.0 (package:test 1.32.0): two files, skipped test, colon in name,
        // and one test that fails twice with two interleaved `[E]` lines.
        let text = "\
00:00 +0: loading test/cart_test.dart
00:00 +0: test/shop_test.dart: prices
00:00 +1: test/cart_test.dart: ok
00:00 +2: test/shop_test.dart: fails twice
00:00 +2: test/cart_test.dart: later
  Skip: not yet
00:00 +2 ~1: test/shop_test.dart: fails twice
00:00 +2 ~1 -1: test/cart_test.dart: cart adds: with colon
00:00 +2 ~1 -2: test/shop_test.dart: fails twice [E]
  Expected: <2>
    Actual: <1>
  
  package:matcher           expect
  test/shop_test.dart 11:5  main.<fn>
  
00:00 +2 ~1 -2: test/cart_test.dart: cart adds: with colon [E]
  Expected: <2>
    Actual: <1>
  
  package:matcher           expect
  test/cart_test.dart 12:7  main.<fn>.<fn>
  
00:00 +2 ~1 -2: test/shop_test.dart: fails twice [E]
  teardown boom
  package:matcher          fail
  test/shop_test.dart 9:7  main.<fn>.<fn>
  
00:00 +2 ~1 -2: Some tests failed.

Failing tests:
  test/cart_test.dart: cart adds: with colon
  test/shop_test.dart: fails twice

Consider enabling the flag chain-stack-traces to receive more detailed exceptions.
For example, 'dart test --chain-stack-traces'.
";
        let names = ["test/cart_test.dart > cart adds: with colon", "test/shop_test.dart > fails twice"];
        reads(text, 2, 2, 1, &names);
        all_or_none(text, "  test/shop_test.dart: fails twice\n");

        // Flutter 3.50.0 writes absolute paths in `Failing tests:`; `without_root` strips the project root.
        let flutter = "\
00:00 +0: loading /w/test/cart_test.dart
00:00 +2 ~1 -2: /w/test/shop_test.dart: fails twice [E]
  Expected: <2>
    Actual: <1>
  
  package:matcher                                     expect
  package:flutter_test/src/widget_tester.dart 473:18  expect
  test/shop_test.dart 11:5                            main.<fn>
  
00:00 +2 ~1 -2: Some tests failed.

Failing tests:
  /w/test/cart_test.dart: cart adds: with colon
  /w/test/shop_test.dart: fails twice
";
        reads(&without_root(flutter, "/w".as_ref()), 2, 2, 1, &names);

        // Without the timestamp prefix, as in package:test's own expanded reporter output.
        let untimed = "\
+0: loading test.dart
+0 -1: failure 1 [E]
  oh no
+1 -2: failure 2 [E]
  oh no
+2 -2: Some tests failed.

Failing tests:
  test.dart: failure 1
  test.dart: failure 2
";
        reads(untimed, 2, 2, 0, &["test.dart > failure 1", "test.dart > failure 2"]);

        // Older versions and `-r compact` omit `Failing tests:` (compact also pads trailing spaces).
        let no_list = "\
00:00 +2 ~1 -2: test/cart_test.dart: cart adds: with colon [E]   
  Expected: <2>
    Actual: <1>
00:00 +2 ~1 -2: Some tests failed.   

Consider enabling the flag chain-stack-traces to receive more detailed exceptions.
";
        reads(no_list, 2, 2, 1, &[]);

        // All passing (with and without skipped), all skipped, and empty suite.
        let ok = read(true, "00:00 +0: loading test/pass_only_test.dart\n00:00 +1 ~1: All tests passed!\n");
        assert_eq!((ok.failed.len(), numbers(&ok)), (0, [Some(1), None, Some(1)]));
        let ok_plain = read(true, "00:00 +3: All tests passed!\n");
        assert_eq!((ok_plain.failed.len(), numbers(&ok_plain)), (0, [Some(3), None, Some(0)]));
        let all_skip =
            read(true, "00:00 +0: loading test/all_skip_test.dart\n00:00 +0 ~1: All tests skipped.\n");
        assert_eq!((all_skip.failed.len(), numbers(&all_skip)), (0, [Some(0), None, Some(1)]));
        let empty =
            read(false, "00:00 +0: loading test/empty_test.dart\nNo tests ran.\nNo tests were found.\n");
        assert_eq!((empty.failed.len(), numbers(&empty)), (0, [None, None, None]));

        // A file that fails to compile lists `loading <path>` as the failure: give counts and no names.
        let compile_err = "\
00:00 +0: loading test/broken_compile_test.dart
00:00 +0 -1: loading test/broken_compile_test.dart [E]
  Failed to load \"test/broken_compile_test.dart\":
  test/broken_compile_test.dart:3:3: Error: Method not found: 'undefinedFunction'.
00:00 +0 -1: Some tests failed.

Failing tests:
  test/broken_compile_test.dart: loading test/broken_compile_test.dart
";
        reads(compile_err, 0, 1, 0, &[]);

        let mixed_compile_err = "\
00:00 +1 ~1 -2: Some tests failed.

Failing tests:
  test/broken_compile_test.dart: loading test/broken_compile_test.dart
  test/cart_test.dart: cart adds: with colon
";
        reads(mixed_compile_err, 1, 2, 1, &[]);

        // More than 5 failures: package:test truncates `Failing tests:` with `... and N more`.
        let truncated = "\
00:00 +0 -6: Some tests failed.

Failing tests:
  test/six_fail_test.dart: fail 1
  test/six_fail_test.dart: fail 2
  test/six_fail_test.dart: fail 3
  test/six_fail_test.dart: fail 4
  ... and 2 more
";
        reads(truncated, 0, 6, 0, &[]);

        // Two failing tests with the same name in one file are both kept.
        let dup = "\
00:00 +0 -2: Some tests failed.

Failing tests:
  test/dup_test.dart: same
  test/dup_test.dart: same
";
        reads(dup, 0, 2, 0, &["test/dup_test.dart > same", "test/dup_test.dart > same (time 2)"]);

        // `setUpAll` failure has a file and hook name; an incomplete test does not fit.
        let setup_all = "\
00:00 +0 -1: Some tests failed.

Failing tests:
  test/setup_fail_test.dart: (setUpAll)
";
        reads(setup_all, 0, 1, 0, &["test/setup_fail_test.dart > (setUpAll)"]);
        let did_not_complete = "\
00:00 +0 -1: Some tests failed.

Failing tests:
  test/hang_test.dart: hung (did not complete)
";
        reads(did_not_complete, 0, 1, 0, &[]);
    }

    #[test]
    fn leaves_other_tools_alone() {
        // rails/thor, with RSpec: no `Failed examples:` list, so names stay empty while passed is counted.
        let rspec = "  1) Thor::Group#invoke allows to invoke a class from the class binding
     Failure/Error: expect(@content).to match(/1\\n2\\n3\\n4\\n5\\n/)

910 examples, 20 failures
";
        assert_eq!((read(false, rspec).failed.len(), read(false, rspec).passed), (0, Some(890)));
        // Go has names with a `/` for the parts of a test. Only there the outer name goes.
        let go = "--- FAIL: TestA (0.00s)\n    --- FAIL: TestA/big (0.00s)\nFAIL\tx 0.1s\n";
        assert_eq!(read(false, go).failed, ["TestA/big"]);
    }

    // The two groups of `node --test` in one file, each with a test called `adds`. The first one fails.
    const NODE_TAP: &str = "\
TAP version 13
# Subtest: cart
    # Subtest: adds
    not ok 1 - adds
      ---
      type: 'test'
      location: '/w/test/a.test.js:4:26'
      failureType: 'testCodeFailure'
      ...
    1..1
not ok 1 - cart
  ---
  type: 'suite'
  location: '/w/test/a.test.js:4:1'
  failureType: 'subtestsFailed'
  ...
# Subtest: order
    # Subtest: adds
    ok 1 - adds
      ---
      type: 'test'
      ...
    1..1
ok 2 - order
  ---
  type: 'suite'
  ...
1..2
# tests 2
# suites 2
# pass 1
# fail 1
# cancelled 0
# skipped 0
# todo 0
";
    const NODE_SPEC: &str = "\
▶ cart
  ✖ adds (0.374541ms)
✖ cart (0.635959ms)
▶ order
  ✔ adds (0.036292ms)
✔ order (0.070458ms)
ℹ tests 2
ℹ suites 2
ℹ pass 1
ℹ fail 1
ℹ cancelled 0
ℹ skipped 0
ℹ todo 0

✖ failing tests:

test at test/a.test.js:4:26
✖ adds (0.374541ms)
";
    // Node 18 writes a group that failed like any other.
    const NODE_18_SPEC: &str = "\
▶ cart
  ✖ adds (0.553125ms)

▶ cart (1.205291ms)

▶ order
  ✔ adds (0.042625ms)
▶ order (0.112125ms)

ℹ tests 2
ℹ suites 2
ℹ pass 1
ℹ fail 1
ℹ cancelled 0
ℹ skipped 0
ℹ todo 0

✖ failing tests:

test at test/a.test.js:4:26
✖ adds (0.553125ms)
";

    #[test]
    fn node_names_have_the_file_and_the_groups() {
        for text in [NODE_TAP, NODE_SPEC, NODE_18_SPEC] {
            let text = &*without_root(text, "/w".as_ref());
            let c = reads(text, 1, 1, 0, &["test/a.test.js › cart › adds"]);
            assert_eq!(c.each.as_ref(), Some(&c.failed));
            assert!(c.which.is_empty(), "{c:?}");
            // A count that does not fit, or a line that is lost.
            let more = text.replace("fail 1", "fail 3").replace("tests 2", "tests 4");
            let lost = text.replacen("✖ adds", "adds", 1).replacen("    not ok 1 - adds", "", 1);
            for bad in [more, lost] {
                let c = read(false, &bad);
                assert!(c.failed.is_empty() && c.each.is_none(), "{bad}{c:?}");
            }
        }
    }

    #[test]
    fn node_says_which_of_two_tests_with_one_name_failed() {
        // Both groups are called `cart` now, so they differ only in their place.
        let same = |text: &str| read(false, &without_root(text, "/w".as_ref()).replace("order", "cart"));
        for text in [NODE_TAP, NODE_SPEC, NODE_18_SPEC] {
            let c = same(text);
            assert!(c.which["test/a.test.js › cart › adds"].iter().eq(["1 of 2"]), "{text}");
        }
    }

    #[test]
    fn node_counts_a_test_around_others_but_does_not_name_it() {
        let text = "\
TAP version 13
    not ok 1 - child
      ---
      type: 'test'
      location: 'a.test.js:12:67'
      failureType: 'testCodeFailure'
      error: |-
        type: 'suite'
      ...
    1..1
not ok 1 - parent
  ---
  type: 'test'
  location: 'a.test.js:12:1'
  failureType: 'subtestsFailed'
  ...
not ok 2 - a \\# b # TODO
  ---
  type: 'test'
  location: 'a.test.js:14:1'
  failureType: 'testCodeFailure'
  ...
    not ok 1 - one
      ---
      type: 'test'
      location: 'b.test.js:4:70'
      failureType: 'cancelledByParent'
      ...
not ok 3 - hook \\# 1
  ---
  type: 'suite'
  location: 'b.test.js:4:1'
  failureType: 'hookFailed'
  ...
not ok 4 - c.test.js
  ---
  type: 'test'
  location: 'c.test.js:1:1'
  failureType: 'testCodeFailure'
  ...
# tests 5
# suites 1
# pass 0
# fail 3
# cancelled 1
# skipped 0
# todo 1
";
        let names =
            ["a.test.js › parent › child", "b.test.js › hook # 1 › one", "b.test.js › hook # 1", "c.test.js"];
        assert!(reads(text, 0, 4, 1, &names).each.is_some());
        let text = "\
▶ parent
  ✖ child (0.1ms)
✖ parent (0.5ms)
✖ a # b (0.1ms) # TODO
▶ hook # 1
  ✖ one
✖ hook # 1 (0.05ms)
✖ c.test.js (16.9ms)
ℹ tests 5
ℹ suites 1
ℹ pass 0
ℹ fail 3
ℹ cancelled 1
ℹ skipped 0
ℹ todo 1

✖ failing tests:

test at a.test.js:12:67
✖ child (0.1ms)

test at a.test.js:14:1
✖ a # b (0.1ms) # TODO

test at b.test.js:4:70
✖ one

test at b.test.js:4:1
✖ hook # 1 (0.05ms)

test at c.test.js:1:1
✖ c.test.js (16.9ms)
";
        assert!(reads(text, 0, 4, 1, &names).each.is_some());
    }

    #[test]
    fn tools_that_list_every_test_say_which_one_failed() {
        // Mocha, two files with the same group.
        let mocha = "\
> mocha

  cart
    1) adds

  cart
    ✔ adds


  1 passing (24ms)
  1 failing

  1) cart
       adds:

      AssertionError [ERR_ASSERTION]: 1 == 2
      at Context.<anonymous> (mo/b.js:2:50)
      at process.processImmediate (node:internal/timers:485:21)
";
        let which = |text: &str| read(false, text).which.into_values().flatten().collect::<Vec<_>>();
        assert_eq!(which(mocha), ["1 of 2"]);
        assert_eq!(which(&mocha.replacen("  cart\n    ✔", "  order\n    ✔", 1)), [""; 0]);
        // Its reporter `dot` lists none, so the file has to do.
        let dot = format!("  !.\n\n{}", &mocha[mocha.find("  1 passing").unwrap()..]);
        assert_eq!(which(&dot), ["mo/b.js"]);
        let slow = dot
            .replace(
                "AssertionError [ERR_ASSERTION]: 1 == 2",
                "Error: Timeout of 20ms exceeded. If returning a Promise, ensure it resolves. (mo/b.js)",
            )
            .replace(
                "at Context.<anonymous> (mo/b.js:2:50)",
                "at listOnTimeout (node:internal/timers:588:17)",
            );
        assert_eq!(which(&slow), ["mo/b.js"]);
        let jest = "\
FAIL je/a.test.js
  cart
    ✓ adds (1 ms)
    ✕ adds (2 ms)
    ✓ fine

  ● cart › adds

    expect(received).toBe(expected) // Object.is equality

Tests:       1 failed, 2 passed, 3 total
";
        assert_eq!(which(jest), ["2 of 2"]);
        let vitest = "\
> vitest run
 ❯ a.test.mjs (3 tests | 1 failed) 3ms
   ✓ cart > adds 0ms
   × cart > adds 2ms
     → expected 1 to be 2 // Object.is equality
   ✓ cart > fine 0ms

 FAIL  a.test.mjs > cart > adds
AssertionError: expected 1 to be 2 // Object.is equality

      Tests  1 failed | 2 passed (3)
";
        assert_eq!(which(vitest), ["2 of 2"]);
    }
}
