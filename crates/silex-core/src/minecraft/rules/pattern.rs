//! 无 panic、抗 ReDoS 的轻量 Thompson NFA 正则匹配器，用于 `rules[].os.version`。
//!
//! 支持 `^`、`$`、`.`、`|`、`(...)`、`(?:...)`、`*`、`+`、`?`、`[...]`/`[^...]`（含范围与转义）、
//! `\d`/`\D`/`\w`/`\W`/`\s`/`\S` 以及反斜杠转义；畸形表达式统一返回 `false`。

const MAX_NESTING_DEPTH: usize = 64;
const MAX_NFA_STATES: usize = 2048;

/// 判断 `version` 是否匹配 `pattern`（任意非法正则或超限表达式均安全返回 `false`）。
pub(super) fn matches_os_version_pattern(version: &str, pattern: &str) -> bool {
    let mut c = Compiler {
        chars: pattern.chars().collect(),
        pos: 0,
        states: Vec::new(),
    };
    let Some(frag) = c.parse_expr(0) else {
        return false;
    };
    if c.peek().is_some() {
        return false;
    }
    let Some(done) = c.push(State::Match) else {
        return false;
    };
    c.patch(frag.end, done);
    let chars: Vec<char> = version.chars().collect();
    simulate_nfa(&c.states, frag.start, &chars)
}

#[derive(Clone, Copy)]
struct Frag {
    start: usize,
    end: usize,
}

#[derive(Clone, Copy)]
enum Atom {
    Any,
    Lit(char),
    Digit,
    NonDigit,
    Word,
    NonWord,
    Space,
    NonSpace,
}

impl Atom {
    fn from_escape(ch: char) -> Self {
        match ch {
            'd' => Self::Digit,
            'D' => Self::NonDigit,
            'w' => Self::Word,
            'W' => Self::NonWord,
            's' => Self::Space,
            'S' => Self::NonSpace,
            other => Self::Lit(other),
        }
    }

    fn matches(self, ch: char) -> bool {
        let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        match self {
            Self::Any => ch != '\n',
            Self::Lit(c) => ch == c,
            Self::Digit => ch.is_ascii_digit(),
            Self::NonDigit => !ch.is_ascii_digit(),
            Self::Word => is_word(ch),
            Self::NonWord => !is_word(ch),
            Self::Space => ch.is_whitespace(),
            Self::NonSpace => !ch.is_whitespace(),
        }
    }
}

#[derive(Clone, Copy)]
enum ClassItem {
    Single(Atom),
    Range(char, char),
}

enum Matcher {
    Atom(Atom),
    Class(bool, Vec<ClassItem>),
}

impl Matcher {
    fn matches(&self, ch: char) -> bool {
        match self {
            Self::Atom(atom) => atom.matches(ch),
            Self::Class(negated, items) => {
                let hit = items.iter().any(|item| match *item {
                    ClassItem::Single(atom) => atom.matches(ch),
                    ClassItem::Range(a, b) => a <= ch && ch <= b,
                });
                hit != *negated
            }
        }
    }
}

enum State {
    Match,
    Char(Matcher, usize),
    Split(usize, usize),
    Jump(usize),
    Start(usize),
    End(usize),
}

struct Compiler {
    chars: Vec<char>,
    pos: usize,
    states: Vec<State>,
}

impl Compiler {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn push(&mut self, state: State) -> Option<usize> {
        if self.states.len() >= MAX_NFA_STATES {
            return None;
        }
        let idx = self.states.len();
        self.states.push(state);
        Some(idx)
    }

    fn patch(&mut self, idx: usize, target: usize) {
        if let Some(State::Jump(out)) = self.states.get_mut(idx) {
            *out = target;
        }
    }

    fn atom(&mut self, matcher: Matcher) -> Option<Frag> {
        let end = self.push(State::Jump(0))?;
        Some(Frag {
            start: self.push(State::Char(matcher, end))?,
            end,
        })
    }

    fn parse_expr(&mut self, depth: usize) -> Option<Frag> {
        if depth > MAX_NESTING_DEPTH {
            return None;
        }
        let mut left = self.parse_branch(depth)?;
        while self.peek() == Some('|') {
            self.next();
            let right = self.parse_branch(depth)?;
            let end = self.push(State::Jump(0))?;
            self.patch(left.end, end);
            self.patch(right.end, end);
            left = Frag {
                start: self.push(State::Split(left.start, right.start))?,
                end,
            };
        }
        Some(left)
    }

    fn parse_branch(&mut self, depth: usize) -> Option<Frag> {
        let mut acc: Option<Frag> = None;
        while let Some(ch) = self.peek() {
            if matches!(ch, '|' | ')') {
                break;
            }
            let part = self.parse_piece(depth)?;
            acc = Some(match acc {
                Some(prev) => {
                    self.patch(prev.end, part.start);
                    Frag {
                        start: prev.start,
                        end: part.end,
                    }
                }
                None => part,
            });
        }
        match acc {
            Some(frag) => Some(frag),
            None => {
                let e = self.push(State::Jump(0))?;
                Some(Frag { start: e, end: e })
            }
        }
    }

    fn parse_piece(&mut self, depth: usize) -> Option<Frag> {
        let (atom, quantifiable) = match self.peek()? {
            '^' | '$' => {
                let is_start = self.next()? == '^';
                let end = self.push(State::Jump(0))?;
                let st = if is_start {
                    State::Start(end)
                } else {
                    State::End(end)
                };
                (
                    Frag {
                        start: self.push(st)?,
                        end,
                    },
                    false,
                )
            }
            '(' => (self.parse_group(depth + 1)?, true),
            '[' => (self.parse_class()?, true),
            '\\' => {
                self.next();
                let a = Atom::from_escape(self.next()?);
                (self.atom(Matcher::Atom(a))?, true)
            }
            '.' => {
                self.next();
                (self.atom(Matcher::Atom(Atom::Any))?, true)
            }
            '*' | '+' | '?' | ')' => return None,
            lit => {
                self.next();
                (self.atom(Matcher::Atom(Atom::Lit(lit)))?, true)
            }
        };

        let Some(q) = self.peek().filter(|c| matches!(c, '*' | '+' | '?')) else {
            return Some(atom);
        };
        if !quantifiable {
            return None;
        }
        self.next();
        if self.peek().is_some_and(|c| matches!(c, '*' | '+' | '?')) {
            return None;
        }

        let end = self.push(State::Jump(0))?;
        let start = match q {
            '?' => {
                self.patch(atom.end, end);
                self.push(State::Split(atom.start, end))?
            }
            '*' => {
                let sp = self.push(State::Split(atom.start, end))?;
                self.patch(atom.end, sp);
                sp
            }
            '+' => {
                let sp = self.push(State::Split(atom.start, end))?;
                self.patch(atom.end, sp);
                atom.start
            }
            _ => return None,
        };
        Some(Frag { start, end })
    }

    fn parse_group(&mut self, depth: usize) -> Option<Frag> {
        if self.next()? != '(' || depth > MAX_NESTING_DEPTH {
            return None;
        }
        if self.peek() == Some('?') {
            self.next();
            if self.next() != Some(':') {
                return None;
            }
        }
        let inner = self.parse_expr(depth)?;
        (self.next() == Some(')')).then_some(inner)
    }

    fn parse_class(&mut self) -> Option<Frag> {
        if self.next()? != '[' {
            return None;
        }
        let negated = self.peek() == Some('^') && self.next().is_some();
        let mut items = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == ']' {
                self.next();
                return if items.is_empty() {
                    None
                } else {
                    self.atom(Matcher::Class(negated, items))
                };
            }
            let first = self.parse_class_atom()?;
            if self.peek() == Some('-')
                && self.chars.get(self.pos + 1).is_some_and(|n| *n != ']')
                && let Atom::Lit(a) = first
            {
                self.next();
                let Atom::Lit(b) = self.parse_class_atom()? else {
                    return None;
                };
                if a > b {
                    return None;
                }
                items.push(ClassItem::Range(a, b));
            } else {
                items.push(ClassItem::Single(first));
            }
        }
        None
    }

    fn parse_class_atom(&mut self) -> Option<Atom> {
        let ch = self.next()?;
        Some(if ch == '\\' {
            Atom::from_escape(self.next()?)
        } else {
            Atom::Lit(ch)
        })
    }
}

fn simulate_nfa(states: &[State], start: usize, chars: &[char]) -> bool {
    let mut visited = vec![0u32; states.len()];
    let mut stamp = 0u32;
    let (mut cur, mut nxt, mut stack) = (Vec::new(), Vec::new(), Vec::new());

    let closure = |entry, pos, stp, vis: &mut [u32], out: &mut Vec<usize>, stk: &mut Vec<usize>| {
        stk.clear();
        stk.push(entry);
        while let Some(idx) = stk.pop() {
            if vis.get(idx).copied() == Some(stp) {
                continue;
            }
            let Some(slot) = vis.get_mut(idx) else {
                continue;
            };
            *slot = stp;
            match states.get(idx) {
                Some(State::Jump(t)) => stk.push(*t),
                Some(State::Split(a, b)) => stk.extend([*b, *a]),
                Some(State::Start(t)) if pos == 0 => stk.push(*t),
                Some(State::End(t)) if pos == chars.len() => stk.push(*t),
                Some(State::Match | State::Char(..)) => out.push(idx),
                _ => {}
            }
        }
    };

    for start_pos in 0..=chars.len() {
        cur.clear();
        stamp = stamp.wrapping_add(1).max(1);
        closure(start, start_pos, stamp, &mut visited, &mut cur, &mut stack);
        let mut pos = start_pos;
        loop {
            if cur
                .iter()
                .any(|&i| matches!(states.get(i), Some(State::Match)))
            {
                return true;
            }
            let Some(&ch) = chars.get(pos) else { break };
            nxt.clear();
            stamp = stamp.wrapping_add(1).max(1);
            for &i in &cur {
                if let Some(State::Char(m, out)) = states.get(i)
                    && m.matches(ch)
                {
                    closure(*out, pos + 1, stamp, &mut visited, &mut nxt, &mut stack);
                }
            }
            if nxt.is_empty() {
                break;
            }
            std::mem::swap(&mut cur, &mut nxt);
            pos += 1;
        }
    }
    false
}
