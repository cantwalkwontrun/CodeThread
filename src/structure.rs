use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};
use tree_sitter::{Language, Node, Parser};

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Module {
    pub key: u64,
    pub functions: u32,
    pub classes: u32,
    pub branches: u32,
    pub calls: u32,
    pub imports: u32,
    pub entries: u32,
    pub parallel: u32,
    pub recursive: u32,
    pub incoming: u32,
    pub bytes: u64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub calls: u32,
    pub imports: u32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Function {
    pub module: usize,
    pub branches: u32,
    pub incoming: u32,
    pub entry: bool,
    pub recursive: bool,
    pub parallel: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pulse {
    pub start: f32,
    pub duration: f32,
    pub from: usize,
    pub to: usize,
    pub lane: usize,
    pub strength: f32,
    pub reverse: bool,
}
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    #[serde(skip)]
    pub local: Local,
    pub excluded_entries: Option<usize>,
    pub coverage: Vec<[usize; 2]>,
    pub trace_threads: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outcomes: Vec<crate::live::Outcome>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub epochs: Vec<crate::live::Epoch>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub source_lanes: Vec<u8>,
    pub modules: Vec<Module>,
    pub functions: Vec<Function>,
    pub edges: Vec<Edge>,
    pub links: Vec<(usize, usize)>,
    pub parsed: usize,
    pub partial: usize,
    pub languages: BTreeMap<String, u32>,
    pub commits: Vec<Pulse>,
    pub trace: Vec<Pulse>,
    pub recorded: usize,
    pub threads: usize,
    pub history_note: String,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Repository {
    pub name: String,
    pub revision: String,
    pub included: usize,
    pub modules: usize,
    pub parsed: usize,
    pub functions: usize,
    pub links: usize,
    pub checkout: usize,
}
// Inspection labels stay in memory and never enter a saved scene or renderer equality.
#[derive(Debug, Default, Clone)]
pub struct Local {
    pub editor_document: Option<String>,
    pub remote_sources: Vec<String>,
    pub source_title: String,
    pub repositories: Vec<Repository>,
    pub module_repository: Vec<usize>,
    pub root_repository: Vec<usize>,
    pub stream_names: [String; 4],
    // A profile is immutable after analysis. Avoid rerunning its edge
    // reduction for every tile, time sample and preview frame.
    pub layout_stats: std::sync::OnceLock<crate::mapping::LayoutStats>,
    pub dependency_shape: std::sync::OnceLock<crate::live::Epoch>,
    pub direct_imports: HashSet<(usize, usize)>,
    pub branches: Vec<String>,
    pub folder: Option<std::path::PathBuf>,
    pub url: Option<String>,
    pub roots: Vec<String>,
    pub included: Vec<String>,
    pub empty_sources: HashSet<String>,
    pub excluded: Vec<String>,
    pub skip_reasons: std::collections::HashMap<String, &'static str>,
    pub paths: Vec<String>,
    pub scopes: Vec<String>,
    pub revisions: Vec<String>,
    pub respects_ignore: bool,
    pub includes_vendor: bool,
    pub symbols: Vec<String>,
    pub trace: Vec<String>,
    pub thread_names: Vec<String>,
    pub commits: Vec<String>,
}
impl PartialEq for Local {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
pub fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325, |h, b| {
        (h ^ b as u64).wrapping_mul(1099511628211)
    })
}
pub fn language(path: &Path) -> Option<(&'static str, Language)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let (name, l) = match ext.as_str() {
        "lua" => ("Lua", tree_sitter_lua::LANGUAGE),
        "rs" => ("Rust", tree_sitter_rust::LANGUAGE),
        "js" | "jsx" | "cjs" | "mjs" => ("JavaScript", tree_sitter_javascript::LANGUAGE),
        "ts" | "cts" | "mts" => ("TypeScript", tree_sitter_typescript::LANGUAGE_TYPESCRIPT),
        "tsx" => ("TSX", tree_sitter_typescript::LANGUAGE_TSX),
        "py" | "pyi" | "pyw" => ("Python", tree_sitter_python::LANGUAGE),
        "go" => ("Go", tree_sitter_go::LANGUAGE),
        "java" => ("Java", tree_sitter_java::LANGUAGE),
        "cs" => ("C#", tree_sitter_c_sharp::LANGUAGE),
        "c" | "h" => ("C", tree_sitter_c::LANGUAGE),
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => ("C++", tree_sitter_cpp::LANGUAGE),
        _ => return None,
    };
    Some((name, l.into()))
}

#[derive(Default)]
pub struct Index {
    pub(crate) isolate_repositories: bool,
    pub profile: Profile,
    langs: Vec<&'static str>,
    defs: HashMap<String, Vec<usize>>,
    calls: Vec<(usize, Option<usize>, String)>,
    modules: HashMap<String, Vec<usize>>,
    imports: Vec<(usize, String)>,
}
fn words(s: &str) -> impl DoubleEndedIterator<Item = &str> {
    s.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
        .filter(|s| !s.is_empty())
}
fn field<'a>(n: Node<'_>, key: &str, src: &'a str) -> Option<&'a str> {
    src.get(n.child_by_field_name(key)?.byte_range())
}
fn name<'a>(n: Node<'_>, s: &'a str) -> Option<&'a str> {
    if let Some(v) = field(n, "name", s) {
        return Some(v);
    }
    if let Some(mut d) = n.child_by_field_name("declarator") {
        while let Some(next) = d.child_by_field_name("declarator") {
            d = next;
        }
        return words(s.get(d.byte_range())?).next_back();
    }
    let parent = n.parent()?;
    field(parent, "name", s).or_else(|| field(parent, "key", s))
}
impl Index {
    pub fn add(&mut self, path: &str, text: &str, bytes: u64) {
        let p = Path::new(path);
        let mid = self.profile.modules.len();
        self.profile.local.paths.push(path.to_owned());
        let parsed = language(p);
        self.langs.push(match parsed.as_ref().map(|x| x.0) {
            Some("JavaScript" | "TypeScript" | "TSX") => "JS",
            Some("C" | "C++") => "C",
            Some(l) => l,
            None => "Text",
        });
        self.profile.modules.push(Module {
            key: hash(path),
            bytes,
            ..Default::default()
        });
        if let Some(stem) = p.file_stem().and_then(|v| v.to_str()) {
            let stem = if matches!(stem, "mod" | "index" | "__init__") {
                p.parent()
                    .and_then(|d| d.file_name())
                    .and_then(|d| d.to_str())
                    .unwrap_or(stem)
            } else {
                stem
            };
            self.modules.entry(stem.to_owned()).or_default().push(mid);
        }
        let Some((lang, l)) = parsed else { return };
        if text.is_empty() {
            self.profile.partial += 1;
            return;
        }
        let mut parser = Parser::new();
        if parser.set_language(&l).is_err() {
            self.profile.partial += 1;
            return;
        }
        let Some(tree) = parser.parse(text, None) else {
            self.profile.partial += 1;
            return;
        };
        self.profile.parsed += 1;
        if tree.root_node().has_error() {
            self.profile.partial += 1;
        }
        *self.profile.languages.entry(lang.into()).or_default() += 1;
        let m = &mut self.profile.modules[mid];
        let mut stack = vec![(tree.root_node(), None::<usize>)];
        while let Some((n, mut owner)) = stack.pop() {
            let kind = n.kind();
            match kind {
                "function_item"
                | "function_definition"
                | "function_declaration"
                | "function_expression"
                | "arrow_function"
                | "generator_function_declaration"
                | "method_definition"
                | "method_declaration"
                | "constructor_declaration"
                | "local_function_statement"
                | "closure_expression"
                | "lambda_expression" => {
                    let nm = name(n, text).unwrap_or("");
                    let entry = matches!(
                        nm,
                        "main" | "Main" | "WinMain" | "wmain" | "start" | "__main__"
                    );
                    let id = self.profile.functions.len();
                    if !nm.is_empty() {
                        self.defs.entry(nm.to_owned()).or_default().push(id);
                    }
                    let label = if nm.is_empty() {
                        "anonymous".into()
                    } else {
                        nm.chars().take(100).collect::<String>()
                    };
                    self.profile
                        .local
                        .symbols
                        .push(format!("{label} · line {}", n.start_position().row + 1));
                    self.profile.functions.push(Function {
                        module: mid,
                        branches: 0,
                        incoming: 0,
                        entry,
                        recursive: false,
                        parallel: false,
                    });
                    m.functions += 1;
                    m.entries += u32::from(entry);
                    owner = Some(id);
                }
                "class_definition"
                | "class_declaration"
                | "class_specifier"
                | "struct_item"
                | "struct_specifier"
                | "struct_declaration"
                | "interface_declaration"
                | "trait_item"
                | "record_declaration"
                | "struct_type" => m.classes += 1,
                "if_expression"
                | "if_statement"
                | "elif_clause"
                | "match_arm"
                | "case_clause"
                | "case_statement"
                | "switch_case"
                | "switch_section"
                | "switch_label"
                | "for_statement"
                | "for_expression"
                | "while_expression"
                | "while_statement"
                | "loop_expression"
                | "catch_clause"
                | "except_clause"
                | "conditional_expression"
                | "ternary_expression"
                | "for_in_statement"
                | "expression_case" => {
                    m.branches += 1;
                    if let Some(f) = owner {
                        self.profile.functions[f].branches += 1
                    }
                }
                "call"
                | "function_call"
                | "call_expression"
                | "invocation_expression"
                | "method_invocation"
                | "macro_invocation"
                | "object_creation_expression" => {
                    m.calls += 1;
                    let callee = field(n, "function", text)
                        .or_else(|| field(n, "name", text))
                        .or_else(|| field(n, "macro", text))
                        .or_else(|| field(n, "type", text))
                        .unwrap_or_default();
                    let func = words(callee.split('<').next().unwrap_or(""))
                        .next_back()
                        .unwrap_or("");
                    if matches!(
                        func,
                        "spawn"
                            | "spawn_blocking"
                            | "join"
                            | "gather"
                            | "create_task"
                            | "Promise"
                            | "parallel"
                            | "thread"
                            | "Task"
                            | "async"
                    ) {
                        m.parallel += 1;
                        if let Some(f) = owner {
                            self.profile.functions[f].parallel = true;
                        }
                    }
                    if func == "require" || func == "import" {
                        m.imports += 1;
                        if let Some(arg) = field(n, "arguments", text) {
                            self.imports.push((mid, arg.to_owned()));
                        }
                    } else if !func.is_empty() {
                        self.calls.push((mid, owner, func.to_owned()))
                    }
                }
                "await" | "await_expression" | "go_statement" | "async_block" | "async" => {
                    m.parallel += 1;
                    if let Some(f) = owner {
                        self.profile.functions[f].parallel = true;
                    }
                }
                "use_declaration"
                | "import_statement"
                | "import_from_statement"
                | "import_declaration"
                | "import_spec"
                | "preproc_include"
                | "using_directive"
                | "mod_item" => {
                    if !(lang == "Go" && kind == "import_declaration"
                        || kind == "mod_item" && n.child_by_field_name("body").is_some())
                    {
                        m.imports += 1;
                        let import = field(n, "source", text)
                            .or_else(|| field(n, "path", text))
                            .or_else(|| field(n, "module_name", text))
                            .or_else(|| field(n, "argument", text))
                            .or_else(|| field(n, "name", text))
                            .unwrap_or(&text[n.byte_range()]);
                        self.imports.push((mid, import.to_owned()));
                    }
                }
                "comparison_operator"
                    if lang == "Python" && text[n.byte_range()].contains("__main__") =>
                {
                    m.entries += 1
                }
                _ => {}
            }
            let boundary = stack.len();
            let mut cursor = n.walk();
            if cursor.goto_first_child() {
                loop {
                    let child = cursor.node();
                    if child.is_named() || child.kind() == "async" {
                        stack.push((child, owner));
                    }
                    if !cursor.goto_next_sibling() {
                        break;
                    }
                }
            }
            // LIFO traversal must visit siblings in source order.
            stack[boundary..].reverse();
        }
    }
    pub fn finish(mut self) -> Profile {
        let mut edges = EdgeCounts::new();
        let imports = self.resolve_imports(&mut edges);
        self.resolve_calls(imports, &mut edges);
        self.profile.mark_recursive();
        self.profile.edges = edges
            .into_iter()
            .map(|((from, to), (calls, imports))| Edge {
                from,
                to,
                calls,
                imports,
            })
            .collect();
        let local = &mut self.profile.local;
        for edge in &self.profile.edges {
            if let Some(&idx) = local.module_repository.get(edge.from) {
                local.repositories[idx].links += 1;
            }
        }
        self.profile
    }
    fn resolve_imports(&mut self, edges: &mut EdgeCounts) -> HashSet<(usize, usize)> {
        let mut imports = HashSet::new();
        let mut direct = std::mem::take(&mut self.profile.local.direct_imports);
        let paths: HashMap<_, _> = self
            .profile
            .local
            .paths
            .iter()
            .enumerate()
            .map(|(i, p)| (p.as_str(), i))
            .collect();
        let root = |i| self.profile.local.repository_scope(i);
        let related = |a, b| !self.isolate_repositories || root(a) == root(b);
        for (from, s) in std::mem::take(&mut self.imports) {
            let spec = s
                .trim()
                .trim_matches(|c| matches!(c, '(' | ')' | '\'' | '"' | '<' | '>' | ';'));
            let spec = spec
                .strip_prefix("import ")
                .unwrap_or(spec)
                .split(" as ")
                .next()
                .unwrap_or(spec);
            let head = spec.split("::{").next().unwrap_or(spec);
            if self.langs[from] == "JS" && (head.starts_with("./") || head.starts_with("../")) {
                let mut parts: Vec<_> = self.profile.local.paths[from].split('/').collect();
                parts.pop();
                let mut valid = true;
                for part in head.split('/') {
                    match part {
                        "" | "." => {}
                        ".." => {
                            if parts.pop().is_none() {
                                valid = false;
                                break;
                            }
                        }
                        name => parts.push(name),
                    }
                }
                if valid {
                    let base = parts.join("/");
                    let ts = matches!(
                        Path::new(&self.profile.local.paths[from])
                            .extension()
                            .and_then(|v| v.to_str())
                            .map(str::to_ascii_lowercase)
                            .as_deref(),
                        Some("ts" | "tsx" | "mts" | "cts")
                    );
                    let substitutes: &[&str] = match (ts, base.rsplit_once('.').map(|v| v.1)) {
                        (true, Some("js")) => &["ts", "tsx"],
                        (true, Some("jsx")) => &["tsx"],
                        (true, Some("mjs")) => &["mts"],
                        (true, Some("cjs")) => &["cts"],
                        _ => &[],
                    };
                    let candidates = std::iter::once(base.clone()).chain(
                        substitutes
                            .iter()
                            .map(|ext| format!("{}.{ext}", base.rsplit_once('.').unwrap().0)),
                    );
                    for candidate in candidates.chain(
                        [
                            ".ts",
                            ".tsx",
                            ".js",
                            ".jsx",
                            ".mjs",
                            ".cjs",
                            ".mts",
                            ".cts",
                            "/index.ts",
                            "/index.tsx",
                            "/index.js",
                            "/index.jsx",
                            "/index.mjs",
                            "/index.cjs",
                        ]
                        .into_iter()
                        .map(|suffix| format!("{base}{suffix}")),
                    ) {
                        if let Some(&to) = paths.get(candidate.as_str())
                            && related(from, to)
                            && self.langs[to] == "JS"
                        {
                            if to != from {
                                direct.insert((from, to));
                            }
                            if to != from && imports.insert((from, to)) {
                                edges.entry((from, to)).or_default().1 += 1;
                            }
                            break;
                        }
                    }
                }
                // A missing explicit path must never bind to a different folder.
                continue;
            }
            let path = head.rsplit('/').next().unwrap_or(head);
            let key = if head.contains("::") {
                head.rsplit("::")
                    .find(|x| {
                        self.modules.get(*x).is_some_and(|ids| {
                            ids.iter().any(|&i| {
                                i != from && related(from, i) && self.langs[i] == self.langs[from]
                            })
                        })
                    })
                    .unwrap_or("")
            } else if matches!(self.langs[from], "C" | "JS") {
                path.split('.').next().unwrap_or("")
            } else {
                path.rsplit('.').next().unwrap_or("")
            };
            if let Some(ids) = self.modules.get(key) {
                let mut candidates = ids.iter().copied().filter(|&i| {
                    i != from && related(from, i) && self.langs[i] == self.langs[from]
                });
                if let Some(to) = candidates.next()
                    && candidates.next().is_none()
                    && imports.insert((from, to))
                {
                    edges.entry((from, to)).or_default().1 += 1;
                }
            }
        }
        self.profile.local.direct_imports = direct;
        imports
    }

    fn resolve_calls(&mut self, imports: HashSet<(usize, usize)>, edges: &mut EdgeCounts) {
        let root = |i| self.profile.local.repository_scope(i);
        // Each scope records a unique definition or None for an ambiguous name.
        // Imports are already restricted to the same language and checkout.
        let module_scoped =
            |m: usize| !matches!(self.langs[m], "Go" | "C" | "C#" | "Java" | "Rust");
        let scope = |m: usize| {
            let lang = self.langs[m];
            (
                lang,
                self.isolate_repositories.then(|| root(m)),
                module_scoped(m).then_some(m),
            )
        };
        let mut visible = vec![HashSet::new(); self.langs.len()];
        for (from, to) in imports {
            if module_scoped(from) {
                visible[from].insert(to);
            }
        }
        let mut definitions = HashMap::new();
        for (name, ids) in &self.defs {
            for &id in ids {
                let key = (scope(self.profile.functions[id].module), name.as_str());
                definitions
                    .entry(key)
                    .and_modify(|v| *v = None)
                    .or_insert(Some(id));
            }
        }
        fn unique(mut candidates: impl Iterator<Item = Option<usize>>) -> Option<usize> {
            let first = candidates.next()??;
            candidates.next().is_none().then_some(first)
        }
        // add() appends calls in module order, so only retain one module's cache.
        let mut resolved = HashMap::new();
        let mut previous = None;
        for (from, owner, name) in std::mem::take(&mut self.calls) {
            let Some(ids) = self.defs.get(&name) else {
                continue;
            };
            if previous != Some(from) {
                resolved.clear();
                previous = Some(from);
            }
            let target = *resolved.entry(name).or_insert_with_key(|name| {
                // Search the smaller of the definition list and the visible scopes.
                let imported = &visible[from];
                if ids.len() <= imported.len() {
                    return unique(ids.iter().filter_map(|&id| {
                        let m = self.profile.functions[id].module;
                        (m == from || imported.contains(&m)).then_some(Some(id))
                    }));
                }
                unique(
                    std::iter::once(from)
                        .chain(imported.iter().copied())
                        .filter_map(|m| definitions.get(&(scope(m), name.as_str())).copied()),
                )
            });
            let Some(id) = target else { continue };
            let func = &mut self.profile.functions[id];
            func.incoming += 1;
            let to = func.module;
            self.profile.modules[to].incoming += 1;
            edges.entry((from, to)).or_default().0 += 1;
            if let Some(parent) = owner {
                self.profile.links.push((parent, id));
            }
        }
    }
}

type EdgeCounts = BTreeMap<(usize, usize), (u32, u32)>;

impl Local {
    // Independently cloned projects can define the same symbol. Prefer
    // checkout identity and fall back to the root prefix for local folders.
    fn repository_scope(&self, i: usize) -> Result<usize, &str> {
        self.module_repository
            .get(i)
            .map(|&r| self.repositories[r].checkout)
            .ok_or_else(|| self.paths[i].split('/').next().unwrap_or_default())
    }
}

impl Profile {
    fn mark_recursive(&mut self) {
        // Strongly connected components identify both direct and mutual recursion.
        let mut graph = petgraph::graph::DiGraph::<(), ()>::new();
        for _ in &self.functions {
            graph.add_node(());
        }
        for &(a, b) in &self.links {
            graph.add_edge((a as u32).into(), (b as u32).into(), ());
            if a == b {
                self.functions[a].recursive = true;
            }
        }
        for component in petgraph::algo::kosaraju_scc(&graph) {
            if component.len() > 1 {
                for id in component {
                    self.functions[id.index()].recursive = true;
                }
            }
        }
        for f in &self.functions {
            if f.recursive {
                self.modules[f.module].recursive += 1;
            }
        }
    }

    // Assign related modules to the same primary stream. Only numeric routing
    // survives a save. Paths and workspace names belong to the active import.
    pub fn group_sources(&mut self) -> Option<[u64; 4]> {
        let local = &mut self.local;
        let mut paths: Vec<&str> = local.paths.iter().map(String::as_str).collect();
        if paths.len() < 2 {
            return None;
        }
        let multi = local.roots.len() > 1;
        if !multi {
            // Unwrap a common archive or project directory.
            while let Some((dir, _)) = paths[0].split_once('/') {
                if !paths
                    .iter()
                    .all(|p| p.split_once('/').is_some_and(|(d, _)| d == dir))
                {
                    break;
                }
                for p in &mut paths {
                    *p = p.split_once('/').unwrap().1;
                }
            }
        }
        let nested = paths.iter().any(|p| p.contains('/'));
        let mut totals = BTreeMap::<&str, u64>::new();
        for (path, module) in paths.iter_mut().zip(&self.modules) {
            if nested {
                *path = path.split_once('/').map_or("", |(dir, _)| dir);
            }
            *totals.entry(*path).or_default() += module.bytes.max(1);
        }
        let mut order: Vec<_> = totals.into_iter().collect();
        order.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
        let mut sizes = [0; 4];
        let mut slots = HashMap::new();
        for (i, (key, bytes)) in order.iter().enumerate() {
            let lane = i.min(3);
            slots.insert(*key, lane as u8);
            sizes[lane] += bytes;
            if i >= 4 {
                continue;
            }
            let label = if i == 3 && order.len() > 4 {
                format!("Other ({})", order.len() - 3)
            } else if multi {
                let prefix = format!("{key}/");
                local
                    .roots
                    .iter()
                    .find_map(|s| s.strip_prefix(&prefix))
                    .and_then(|s| Path::new(s).file_name())
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| key.to_string())
            } else if key.is_empty() {
                "Root files".into()
            } else {
                key.to_string()
            };
            local.stream_names[lane] = label;
        }
        self.source_lanes = paths.iter().map(|p| slots[p]).collect();
        Some(sizes)
    }

    pub fn validate(&self) -> Result<(), String> {
        let n = self.modules.len();
        let f = self.functions.len();
        if (!self.source_lanes.is_empty()
            && (self.source_lanes.len() != n || self.source_lanes.iter().any(|&i| i >= 4)))
            || (!self.outcomes.is_empty() && self.outcomes.len() != self.trace.len())
            || self.epochs.len() > 16
            || self.epochs.iter().any(|e| !e.valid())
            || self
                .epochs
                .windows(2)
                .any(|pair| pair[0].phase >= pair[1].phase)
            || self.functions.iter().any(|x| x.module >= n)
            || self.edges.iter().any(|x| x.from >= n || x.to >= n)
            || self.links.iter().any(|&(a, b)| a >= f || b >= f)
            || self.trace.iter().chain(&self.commits).any(|p| {
                p.from >= n
                    || p.to >= n
                    || p.lane >= 4
                    || !p.strength.is_finite()
                    || !(0.0..=1.0).contains(&p.start)
                    || !(0.0..=1.0).contains(&p.duration)
            })
        {
            return Err("Invalid graph or timeline in scene".into());
        }
        Ok(())
    }
}

#[test]
fn repeated_calls_preserve_scope_ambiguity_and_order() {
    let mut index = Index::default();
    index.add("a.js", "export function run() {}", 24);
    index.add(
        "b.js",
        "function run() {} function local() {run(); run();}",
        50,
    );
    index.add(
        "c.js",
        "import './a.js'; function useIt() {run(); run();}",
        49,
    );
    index.add(
        "d.js",
        "import './a.js'; import './b.js'; function both() {run(); run();}",
        65,
    );
    index.add(
        "e.js",
        "function run() {} function run() {} function dup() {run(); run();}",
        66,
    );
    let p = index.finish();
    assert_eq!(p.links, [(2, 1), (2, 1), (3, 0), (3, 0)]);
    assert_eq!(p.functions[0].incoming, 2);
    assert_eq!(p.functions[1].incoming, 2);
}

#[test]
fn foreign_module_cannot_shadow_local_import() {
    let mut index = Index {
        isolate_repositories: true,
        ..Index::default()
    };
    index.add("root-1/main.rs", "use crate::foo::Bar;", 20);
    index.add("root-1/foo.rs", "pub struct Bar;", 15);
    index.add("root-2/Bar.rs", "pub struct Other;", 17);
    let p = index.finish();
    assert!(
        p.edges
            .iter()
            .any(|e| (e.from, e.to, e.imports) == (0, 1, 1))
    );
}
