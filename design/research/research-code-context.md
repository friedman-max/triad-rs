# Tooling to help AI understand large codebases

**Research date:** 2 Dec 2026, America/Los_Angeles (PT, UTC-8).  
**Question:** Could Justin build tooling like [Graphify](https://github.com/Graphify-Labs/graphify) or [PageIndex](https://github.com/VectifyAI/PageIndex) so agents understand large codebases more easily — and how should that interact with TriadJS or a typed Rust domain framework that already holds a single source of truth?

**Method:** Official READMEs, architecture/benchmark docs, and GitHub API verification (`gh repo view`, default-branch `HEAD` commit). Star counts and last-commit dates are as of this check; commit times are converted from UTC to PT. I did not invent repos, stats, or quotes. Stars measure popularity, not accuracy; several 2026 code-graph MCP tools have very large star counts. Commercial products (Cursor, Amp, Greptile, Augment) are described from their official public docs, not from source I could fully audit.

**Short answer:** Yes, this class of tooling is real and crowded. Graphify is a **deterministic AST knowledge graph** (code parse needs no LLM; docs/media can). PageIndex is a **vectorless tree / table-of-contents index for long documents**, not a code graph. For TriadJS or the proposed Rust framework, a **framework-emitted domain model** is strictly better than either for questions about aggregates, commands, events, routes, invariants, and test coverage — because that model is already typed and always as fresh as the last compile. Graphify-like and PageIndex-like tools are still useful around that core: implementation glue, untyped code, long PDFs/specs, and other repos. The first thing worth building is `triad context` (CLI + MCP) that slices the existing model. Do not start by cloning Graphify.

---

## 1. Graphify (Graphify-Labs/graphify)

- **Link:** https://github.com/Graphify-Labs/graphify — docs: https://docs.graphify.com — site: https://graphify.com
- **Maturity:** 156,391 stars; created 3 Apr 2026; last default-branch (`v8`) commit 2 Dec 2026, 4:20 AM PT; **Apache-2.0** (NOTICE: portions previously MIT remain in `LICENSE-MIT`). Not archived. Official PyPI package is `graphifyy` (double y); the CLI is `graphify`.
- **Layout:** Python package under `graphify/` (`detect`, `extract`, `build`, `cluster`, `analyze`, `export`, `serve`, `watch`, language resolvers, `scip_ingest.py`, `cargo_introspect.py`, `pg_introspect.py`), plus `docs/`, `skills/`, `tests/`, `ARCHITECTURE.md`, `BENCHMARKS.md`.

### How it works

Pipeline (from `ARCHITECTURE.md` and https://docs.graphify.com/concepts/architecture):

`detect() → extract() → build() → cluster() → analyze helpers → report → export`

1. **Code (deterministic, local, no LLM):** tree-sitter AST extractors identify functions, classes, files, imports, calls, inheritance, etc., across about 40 languages. SQL and Terraform have structural extractors too. There is also Cargo-manifest introspection and optional SCIP ingest.
2. **Docs and media (optional, may call a model):** Markdown, PDFs, images, audio/video can be given a semantic pass. The README is explicit: a local code parse does not send files to a model; the semantic pass does, and only if a backend is configured.
3. **Merge and resolve:** Cross-file references are linked. Each edge carries a provenance tag:
   - `EXTRACTED` — explicit in the source (import, direct call)
   - `INFERRED` — resolved by a second pass / static evidence (the docs say `INFERRED` does **not** always mean an LLM created it)
   - `AMBIGUOUS` also appears in the extraction schema
4. **Communities:** Leiden clustering when the extra is installed, otherwise NetworkX Louvain. Community *names* can be LLM-generated; `--no-label` / LLM-free labels are supported.
5. **Persist:** `graph.json` (plus `GRAPH_REPORT.md`, optional HTML/wiki/GraphML/Cypher). CLI and MCP query that file. Incremental `--update`, `graphify watch`, and git hooks rebuild changed files. The architecture doc warns that dynamic dispatch, generated code, missing inputs, and stale scans leave gaps.

**Data model:** a **property graph**, not a ToC tree and not a vector index. Nodes are symbols / files / document concepts; edges are relations such as `calls`, `imports`, `inherits`, `mixes_in`, `uses`, with confidence tags. Communities group densely connected subsystems. “God nodes” are high-degree hubs.

**How an agent queries it:**

- Skill: type `/graphify` in Claude Code, Cursor, Codex, Gemini CLI, and many others after `graphify install`.
- CLI: `graphify query "..."`, `path`, `explain`; `/graphify .` to build; `--update` for incremental.
- MCP: local stdio (`uv tool install "graphifyy[mcp]"` then `graphify-mcp` against `graph.json`) or hosted `https://api.graphify.com/mcp`. Tools include `query_graph` (BFS/DFS, depth, token budget, optional seeds), `affected`, `shortest_path`, `get_node` / `get_neighbors`, `get_community` / `god_nodes`, `get_section`, `graph_stats`, plus PR tools. `query_graph` is keyword/question seeding plus graph traversal, not embedding search. Docs: https://docs.graphify.com/open-source/features/mcp-tools
- Hooks can *nudge or (in strict mode) deny* raw Read/Grep until the agent has queried the graph. That is a product choice, not a requirement of the graph itself.

**Build / update cost:** AST graph build is **zero LLM credits**. Clustering is structural. Optional community labeling and docs/media extraction cost model tokens. Incremental extract, watch, and commit hooks keep the graph fresh; a graph marked `needs_update` disables strict Grep denial.

**Accuracy claims and evidence** (`BENCHMARKS.md`, last updated 5 Jul 2026; their own harness):

- Conversational *memory* (not code): LOCOMO n=300, recall@10 **0.497**, QA **45.3%** (supermemory QA 49.7% at ~11× ingest cost; mem0 27.3%). LongMemEval-S n=50, QA **76%**, tied with dense RAG. Judge: Kimi K2.6, second-judge agreement 90.6%, Cohen’s κ 0.81. These measure memory QA, not “understand this repo.”
- Code intelligence: ERPNext (~1M LOC), a fixed agent, **n=6** graded questions, key-fact coverage **82.0%** vs grep/read baseline **70.8%**. That sample is too small to treat as a general result.
- `INFERRED` cross-file edge precision: manual audit of **12** FastAPI production edges on 5 Oct 2026, all correct. They themselves call this a dated spot-check; test-tree homonyms are noisier.
- Temporal: 689 weekly AST checkpoints of ERPNext, 2011–2026, no LLM; graph grew ~7× nodes and ~17× edges.

**Limits:** Static resolution is incomplete (dynamic dispatch, generated code). INFERRED edges can be wrong, especially with name collisions. HTML viz aggregates above 5,000 nodes. Docs/PDF quality depends on the optional semantic pass. The most-cited “0.497 recall” number is a memory-benchmark figure. Hosted MCP / commercial app is a separate product (cross-repo, review, connectors).

**What Justin can borrow:** Deterministic AST graph + explicit EXTRACTED/INFERRED tags + sliced MCP queries + incremental rebuild. Do not borrow the memory-benchmark marketing as evidence that a graph beats grep on every coding task.

---

## 2. PageIndex (VectifyAI/PageIndex)

- **Link:** https://github.com/VectifyAI/PageIndex — docs: https://docs.pageindex.ai — intro: https://pageindex.ai/blog/pageindex-intro
- **Maturity:** 40,874 stars; created 1 Apr 2025; last default-branch commit 1 Dec 2026, 3:39 AM PT; **MIT**. Not archived. Python package `pageindex`.

### How it works

PageIndex is **vectorless, reasoning-based retrieval for long documents** (financial reports, legal filings, manuals, textbooks). It is not a code-knowledge-graph product. Two steps:

1. **Index:** Build a hierarchical **table-of-contents tree**. The README says the *tree structure* is extracted from the PDF’s own layout **without an LLM**; the index model only **summarizes and refines** nodes. Each node has `node_id`, `title`, `start_index`/`end_index` (page range), `summary`, and nested `nodes`. Local store: `./.pageindex`.
2. **Retrieve:** An LLM is given the compact tree (titles, IDs, summaries — **not** full body text), reasons about which nodes are relevant, returns `node_id`s, then the system loads those sections and answers. This can be a single tree-search prompt or an iterative agent. The claim is that relevance needs reasoning, and similarity ≠ relevance.

**Data model:** a **JSON ToC tree** (in-context index), plus a map from `node_id` to raw section text. Not a call graph, not embeddings.

**How an agent queries it:**

- Python SDK: `PageIndexClient.submit_document(...)`, `get_document_structure`, `get_page_content`, `chat(...)`.
- Local mode: your LLM API key; text-based PDFs.
- Cloud mode: PageIndex hosts visual/OCR-free page reading, storage, boxed citations; MCP is listed as a **Cloud** feature in the README comparison table, not local.
- Agent integration: `client.as_openai_tools()`, Anthropic tools, or `client.as_claude_mcp()` for the Claude Agent SDK.

**Build / update cost:** Structure extraction is layout-based (cheap). Summaries use an index model they say can be a cheap/basic one: **about $0.001 per page** with `gpt-5.6-luna` in their local benchmark (a 1,000-page book “a little over a dollar,” 13 seconds to 4.5 minutes across 9–1,098 page docs). Every query then costs a **strong chat model** walking the tree (they recommend spending on `chat=`, not `index=`). Query cost is claimed to stay flatter than stuffing the whole PDF (2.1× cheaper at 52 pages, 16.6× at 420 pages, in their `gpt-5.6-sol` comparison, prompt caching excluded). Re-indexing is per document; there is no AST incremental graph.

**Accuracy claims and evidence:**

- **98.7% FinanceBench** accuracy, “vastly outperforming vector-based RAG” (their chart shows vector RAG around 50%). Evidence: https://vectify.ai/blog/Mafin2.5 and https://github.com/VectifyAI/Mafin2.5-FinanceBench (99 stars; last commit 19 Oct 2025, 10:43 PM PT). This is **financial document QA**, by the authors, not a code-retrieval result. Treat “state of the art” as their reported figure; I did not re-run it.
- Financial QA cost/accuracy across 19 models / 34 configs: https://github.com/VectifyAI/pageindex-benchmarks (4 stars; last commit 16 Nov 2026, 11:59 PM PT).
- Other product claims (Page Search “cut 97% token cost,” Page Extract “#1 on ExtractBench”) are product-blog claims with linked benchmark repos; they are not codebase-understanding results.

**Limits:** Aimed at long professional **documents**, especially PDFs. Local OSS is text-heavy PDFs; scanned/image-rich needs Cloud. Retrieval quality depends on the chat model and on a tree that fits in context. MCP is cloud-oriented. A ToC is the wrong shape for “who calls this function?” or “which tests cover this command?”

**What Justin can borrow:** Hierarchical, LLM-navigable outlines for **specs, ADRs, and long docs**; keep the domain model as a typed graph/JSON dump, not a reasoned ToC.

---

## 3. Survey of the wider field

Star counts and last default-branch commits as of 2 Dec 2026 PT unless noted. Approaches in italics.

### Static / structural code graphs

| Project | Link | Stars | Last commit (PT) | License | Approach |
|---|---|---:|---|---|---|
| GitNexus | https://github.com/abhigyanpatwari/GitNexus | 49,037 | 2 Dec 2026, 10:14 PM | **PolyForm Noncommercial 1.0.0** (not OSI; commercial use restricted) | Indexes symbols, calls, dependencies, execution flows; CLI + MCP + web explorer; `npx gitnexus analyze`. Very popular; license is a hard constraint for a product. |
| codebase-memory-mcp | https://github.com/DeusData/codebase-memory-mcp | 49,536 | 2 Dec 2026, 5:48 PM | MIT | Local persistent graph of code, docs, config, infra; vendored parsers; optional Hybrid LSP; 17 MCP tools; pure C backend. They cite arXiv:2603.27277. |
| code-graph-rag | https://github.com/vitali87/code-graph-rag | 5,463 | 1 Dec 2026, 6:00 PM | MIT | Graph + RAG over monorepos (“query, understand, and edit”). Hybrid, not pure AST. |
| CodeGraphContext | https://github.com/CodeGraphContext/CodeGraphContext | 4,466 | 1 Dec 2026, 11:19 AM | MIT | MCP + CLI that indexes local code into a **graph database** for assistants (CodexGraph-like idea, as a product). |
| code-graph-mcp | https://github.com/sdsrss/code-graph-mcp | 102 | 24 Nov 2026, 5:35 PM | MIT | Tree-sitter AST graph MCP: search, call-graph, HTTP route tracing, impact analysis; 10 languages. |
| Context+ | https://github.com/forloopcodes/contextplus | 1,988 | 13 Jul 2026, 2:40 AM | MIT | MCP mixing RAG, tree-sitter, spectral clustering. “99% accuracy” is a README slogan, not a verified result here. |
| tree-sitter-graph | https://github.com/tree-sitter/tree-sitter-graph | 350 | 11 Dec 2024, 11:13 AM | Apache-2.0 | Library to construct graphs from tree-sitter ASTs (a building block, last main commit ~2 years ago). |

### Compiler / SCIP / LSP / program-analysis graphs

| Project | Link | Stars | Last commit (PT) | License | Approach |
|---|---|---:|---|---|---|
| SCIP | https://github.com/scip-code/scip (moved from sourcegraph/scip) | 912 | 2 Dec 2026, 2:18 PM | Apache-2.0 | Language-agnostic index protocol for precise go-to-def / find-refs. Sourcegraph is transitioning it to independent governance. This is the precise-index standard, not an agent product. |
| Serena | https://github.com/oraios/serena | 31,926 | 27 Nov 2026, 7:49 AM | **App: GPL-3.0-or-later; SolidLSP: MIT** | MCP “IDE for your agent”: symbol-level navigation, refs, renames, via language servers. Live compiler/LSP truth, not a pre-built RAG index. Evaluations on their site are agent testimonials plus their own methodology — useful, not a public SWE-bench leaderboard I re-verified. |
| Kythe | https://github.com/kythe/kythe | 2,171 | 2 Dec 2026, 8:35 PM | Apache-2.0 | Google-origin pluggable code-facts ecosystem (compilation-level). Heavy infrastructure; a lineage for “exact semantic graph,” not an MCP skill. |
| CodeQL | https://github.com/github/codeql | 10,446 | 2 Dec 2026, 10:16 PM | MIT (libraries) | Queryable code databases for security and semantic queries. Extremely precise, expensive to build, QL is a specialist language — poor default for a coding agent, excellent for “find all sinks of X.” |
| Joern | https://github.com/joernio/joern | 3,685 | 2 Dec 2026, 6:37 AM | Apache-2.0 | Code property graphs (CPG) for C/C++/Java/JS/Python/Kotlin/binaries. Security-analysis grade. |
| universal-ctags | https://github.com/universal-ctags/ctags | 7,329 | 2 Dec 2026, 5:30 PM | GPL-2.0 | Classic symbol index. Aider used ctags before tree-sitter; still a cheap tag file, no real type resolution. |

**Sourcegraph Cody / Amp:** Cody is being **sunset 31 Jan 2027** ([Sourcegraph announcement](https://sourcegraph.com/blog/sunsetting-cody-future-of-code-intelligence)); they point customers at Deep Search, SCIP code intelligence, and MCP. Amp began at Sourcegraph and is now a separate coding-agent product; it can consume Sourcegraph MCP (search, SCIP navigation, traces). I did not find a public Amp monorepo equivalent to Graphify to audit.

### Repo maps, packing, and agentic search

| Project | Link | Stars | Last commit (PT) | License | Approach |
|---|---|---:|---|---|---|
| Aider | https://github.com/Aider-AI/aider | 50,342 | 22 May 2026, 7:02 AM | Apache-2.0 | **Repo map:** tree-sitter defs/refs → file graph → personalized **PageRank**, then the top-ranked signatures are stuffed into a token budget. Docs: https://aider.chat/2023/10/22/repomap.html and https://aider.chat/docs/repomap.html. Still the cleanest “cheap, no-LLM, always-on map.” Default-branch activity has been quieter since May 2026. |
| Cursor (product) | https://cursor.com/docs/agent/tools/search, https://cursor.com/blog/fast-regex-search (23 Mar 2026) | n/a (closed) | n/a | proprietary | Current agent **Search** docs: **Instant Grep**, a local regex index (faster than ripgrep on huge monorepos); they state Cursor does **not** store embeddings of the codebase for search. Explore subagent runs parallel search in another window. The March 2026 blog still discusses semantic indexes as something they have used and will keep optimizing — so “Cursor = embeddings RAG” is no longer the official search story. |
| Claude Code | https://www.anthropic.com/research/effective-context-engineering-for-ai-agents, https://claude.com/resources/articles/how-claude-code-works-in-large-codebases-best-practices-and-where-to-start | n/a | n/a | product | **Agentic grep/glob + just-in-time file reads**, plus upfront `CLAUDE.md`. Anthropic argues pre-embedded RAG goes stale and that agents should hold identifiers and load data on demand. Tradeoff: slower than an index; needs starting context so the agent knows where to look. Large-codebase docs also mention **LSP plugins** so definition/reference jumps are not dozens of greps. |
| Cognition SWE-grep | https://cognition.com/blog/swe-grep | n/a | n/a | product | They saw agents spend >60% of the first turn retrieving context. RAG can be inaccurate on multi-hop execution paths and can poison context; agentic search is flexible but slow and polluting. Their answer: a **fast specialized retrieval subagent** (SWE-grep) that returns file/line ranges, not a summary. |
| Continue | https://github.com/continuedev/continue | 36,611 | default-branch HEAD 20 Jul 2026, 9:00 PM PT (GitHub `pushedAt` is later; other branches may be active) | Apache-2.0 | Major open-source coding agent. I did not re-audit its current indexer in source this turn, so I am not asserting a specific embedding vs. grep design. |
| Greptile | https://github.com/greptileai/greptile-vscode (105 stars) | commercial | n/a | proprietary (extension repo exists) | Commercial repo Q&A / PR review. There is no full open-source “Greptile engine” analogous to Graphify. |
| Augment Context Engine | https://www.augmentcode.com/context-engine, https://docs.augmentcode.com/context-services/mcp/overview | commercial | n/a | proprietary | Live semantic index: chunk, embed, incremental reindex, quantized vector search at very large scale; MCP and commit-history/lineage features. This is the high-end **embeddings** product, not a framework model. |

### Pack the repo into a prompt / generate a wiki

| Project | Link | Stars | Last commit (PT) | License | Approach |
|---|---|---:|---|---|---|
| Repomix | https://github.com/yamadashy/repomix | 29,587 | 2 Dec 2026, 7:28 AM | MIT | Pack a repo into one AI-friendly file (token-aware, ignore rules). Great for small/medium dumps; does not scale as a *query* system and is not a graph. |
| Gitingest | https://github.com/coderamp-labs/gitingest | 16,220 | **15 Aug 2025, 6:30 PM PT** | MIT | “Replace hub with ingest” — prompt-friendly extract of a GitHub repo. Popular, but default branch has been stale for more than a year. |
| DeepWiki (Cognition) | https://github.com/CognitionAI/deepwiki | 110 | 22 May 2025, 3:54 PM PT | no SPDX on the repo | “Devin-generated docs for any public repo.” The *product* is hosted (deepwiki.com); this repo is small and has not moved since mid-2025. |
| deepwiki-open | https://github.com/AsyncFuncAI/deepwiki-open | 18,540 | 26 Nov 2026, 6:48 AM | MIT | Open-source wiki generator for GitHub/GitLab/Bitbucket repos (LLM-built documentation). Similar job, community implementation. |

LLM-built wikis are good onboarding; they go stale unless rebuilt, and they can hallucinate architecture. They are not a substitute for a typed domain dump.

### Academic and agent-interface work

- **Aider repo-map** (above): the practical PageRank map.
- **RepoCoder** — Zhang et al., https://arxiv.org/abs/2303.12570; code in https://github.com/microsoft/CodeT (679 stars, MIT, last commit 12 Jun 2023). Iterative retrieval + generation for *repository-level code completion*. Early evidence that vanilla RAG is not enough and retrieval should be iterative.
- **CodexGraph** — Liu et al., https://arxiv.org/abs/2408.03910 (NAACL 2025). LLM agents query a **code graph database** (Cypher-style) instead of similarity search. Evaluated on CrossCodeEval, SWE-bench, EvoCodeBench. The paper points at a ModelScope demo path; the current org repo appears to be https://github.com/modelscope/ms-agent (4,438 stars, Apache-2.0). I did **not** verify that the historical `codexgraph_agent` subdirectory still exists, so treat the paper + arXiv as the primary source.
- **RepoGraph** — https://arxiv.org/abs/2410.14684; code https://github.com/ozyyshr/RepoGraph (309 stars, Apache-2.0, last commit 31 Mar 2025, 11:00 PM PT). Plug-in repository-level graph (tree-sitter defs/refs, k-hop ego graphs) that improved SWE-bench when added to RAG, Agentless, AutoCodeRover, and SWE-agent (paper: Agentless + RepoGraph 29.67% resolve rate in their setting). This is one of the cleaner *code-task* results that a graph helps agents — on a 2024/25 SWE-bench snapshot, not a 2026 frontier-agent study.
- **Agentless** — Xia et al., https://arxiv.org/abs/2407.01489; https://github.com/OpenAutoCoder/Agentless (2,141 stars, MIT, last commit 22 Dec 2024). A **non-agent** pipeline: localize (structure + embeddings + skeletons) → generate patches → test/vote. Competitive with agents on SWE-bench Lite in 2024, at lower cost. Evidence that process + retrieval can beat unconstrained tool-using agents on that benchmark — not evidence that RAG is sufficient forever.
- **SWE-agent ACI** — Yang et al., https://arxiv.org/abs/2405.15793; https://github.com/SWE-agent/SWE-agent (20,912 stars, MIT, last default-branch commit 16 Jul 2026, 8:21 AM PT). The contribution is the **agent-computer interface** (actions and feedback designed for LMs: compact, lint-guarded edits, etc.), not a knowledge graph. Interface design matters as much as the index.

I did not find a single 2026 “SWE-bench retrieval” meta-paper that cleanly declares a winner among graph vs. grep vs. embeddings for current frontier agents. The public trend in *product* writing (Anthropic, Cursor, Cognition) is toward **agentic search, often with a fast subagent**, plus optional precise navigation (LSP/SCIP). Graphs still help on multi-hop “how does X reach Y?” questions when the graph is accurate and queryable.

---

## 4. Taxonomy: what actually works for agents

| Approach | Examples | Pros | Cons | Evidence (honest) |
|---|---|---|---|---|
| **Static AST / knowledge graph** | Graphify, GitNexus, CBM, CodeGraphContext, RepoGraph | Deterministic (often no LLM to build); call/import/impact queries; cheap to refresh incrementally; explainable edges | Misses dynamic behavior; INFERRED edges can be wrong; another artifact to keep fresh; query quality depends on seeding | RepoGraph improved SWE-bench setups in 2024/25. Graphify’s *code* number is n=6. Memory numbers are not code tasks. |
| **Embeddings / RAG** | Augment, older Cursor indexes, Agentless localization, code-graph-rag hybrids | Fast once indexed; good for “find code like this” | Similarity ≠ relevance; stale indexes; weak on multi-hop execution paths; can poison context | Cognition and Anthropic both describe these failure modes. RepoCoder showed iterative retrieval beats one-shot RAG for completion. |
| **LLM-built wiki / summaries** | DeepWiki, deepwiki-open, Graphify `--wiki` | Human-readable onboarding; cheap to paste | Stale and sometimes wrong; expensive to rebuild; not queryable at symbol granularity | Useful qualitatively; not a reliability story. |
| **Tree / ToC reasoning (PageIndex)** | PageIndex | Excellent for long structured *documents*; explainable node picks; no vector DB | Wrong shape for code relations; query cost is LLM tree search; local OSS is PDF-centric | Strong author-reported FinanceBench result; no code-benchmark I verified. |
| **Agentic search (grep/glob/read)** | Claude Code, Cursor Instant Grep, SWE-grep | Always live; no stale index; models are already good at it; simple | Slow on huge repos; context pollution; needs a hint where to start; weak at “all references of this overloaded symbol” | Anthropic and Cursor now officially lean this way. Cognition trains a faster grep subagent rather than abandoning search. |
| **Compiler / LSP / SCIP / CPG** | Serena, SCIP, Kythe, CodeQL, Joern | Precise defs/refs/types; best “truth” for a language | Needs a working language server or compilation; setup cost; not a substitute for domain meaning (“this is an aggregate”) | This is how IDEs already work. Serena’s pitch is to give agents those primitives. Claude’s large-codebase docs recommend LSP plugins for the same reason. |
| **Framework-emitted domain model** | Encore catalog/MCP (prior research); proposed Triad `describe` | Exact, always-fresh, cheap, no LLM; matches how the system *is specified* | Only covers what the framework knows; will not explain arbitrary glue code or vendor libraries | Strong by construction. Nothing in this survey beats “the compiler already knows the model.” |

**Working synthesis for agents in 2026:** A good agent already greps. The tools that add the most are (1) a **small, always-fresh map** of what exists (Aider-style, or a framework dump), (2) **precise symbol navigation** when grep is ambiguous (LSP/SCIP), and (3) a **graph** only for questions that are naturally relational (impact, path, coverage). Precomputing embeddings of the whole repo is the approach both Cursor’s current search docs and Anthropic’s agentic-search writing have moved away from as the default. PageIndex remains the right *document* tool, not the right *code* tool.

---

## 5. The key insight for TriadJS and the Rust framework

TriadJS already treats API spec, implementation, validation, and tests as **one declarative source of truth**. The Rust design under discussion would register aggregates, commands, events, invariants, routes, and scenarios into a compile-time model and dump it (e.g. `cargo triad describe --json`).

That is a different — and better — starting point than Graphify or PageIndex:

| Question | General tool | Framework model |
|---|---|---|
| Which commands does `Account` accept, and what events can they emit? | Best-effort AST or grep; can miss macros/generated code | Exact, from the registration table |
| Which scenarios cover `Withdraw`, and is it uncovered? | Tests must be inferred from filenames or text | Exact coverage edges, can fail the build |
| Invariants / validation rules | Easy to miss, often in generic helpers | First-class if you emit them |
| HTTP route → command → events | A graph *might* infer this | You can emit it as a typed path |
| “Where is this helper used in the SeaORM adapter?” | Graphify / Serena / grep win | The domain dump will not know |
| “Summarize the 80-page design PDF” | PageIndex wins | Out of scope |
| Another team’s non-Triad repo | General tools only | You have no model |

**So: a framework-emitted context graph should beat general-purpose indexers on the domain.** It needs no LLM, cannot drift from the code that just compiled, and can answer sliced queries (`get_aggregate`, `command_coverage`, `route_to_events`, `affected_by(Event)`). Graphify still helps for the **implementation ring** around the model (adapters, generated glue, scripts). PageIndex-style trees still help for **prose and PDFs**. LSP/Serena still helps for **language-level** refactors.

Do not spend the first month reimplementing tree-sitter resolution for 40 languages. That market is already full (and some of the popular tools are non-commercial-licensed). Spend it making the model you already have queryable.

---

## 6. Three buildable designs

### Design A — `triad context` CLI + MCP (build this first)

- **Scope:** Only what the framework already knows. No general parser.
- **Inputs:** The compile-time / declarative domain registry (aggregates, commands, events, invariants, routes, channels, scenarios, coverage, allowed persistence mode, inter-aggregate event flows).
- **Outputs / query API:**
  - `triad context describe --json` (full model) and `--dot` / mermaid for humans
  - MCP / CLI slices: `list_aggregates`, `get_aggregate`, `get_command`, `events_emitted`, `routes`, `scenarios_for(command)`, `uncovered_commands`, `path(route_or_command, event)`, `affected(symbol)` within the model
  - On test failure: print the relevant model slice next to the failing scenario (from the earlier design discussion)
- **Update strategy:** Rebuild is a compile or a `triad` invocation — **zero LLM**, always as fresh as the last typecheck. No watch daemon required if the agent runs the command.
- **Effort (rough):** **Small to medium** if registration already exists (a few days to ~1–2 weeks for a solid MCP + sliced queries + docs). **Larger** if you must first finish the inventory/macro registration layer (that is framework work, not context-tool work).
- **Risks:** Agents ignore the tool and grep anyway (mitigate with a short `AGENTS.md` and good tool descriptions, not with Graphify-style strict denial on day one). The model is incomplete if handlers live outside registration. Over-large dumps blow the context window — slicing is mandatory.
- **Why first:** This is the only design that is *uniquely* enabled by Triad, and it directly delivers “context without documentation.”

### Design B — Implementation graph merged with the framework model (later, maybe never in-house)

- **Scope:** Tree-sitter and/or SCIP/LSP index of the repo, **joined** to Design A’s identifiers (command handler function ↔ command type, route handler ↔ aggregate, test module ↔ scenario).
- **Inputs:** Source tree + Design A dump; optionally rust-analyzer / typescript SCIP; reuse Graphify, Serena, or SCIP rather than writing extractors.
- **Outputs:** The domain graph plus `implemented_by`, `tested_in_file`, `calls`, `imports`. Queries like “show the handler and its callers for `Withdraw`.”
- **Update strategy:** Incremental on file change, or regenerate in CI and on hook. AST only — no LLM required. Optional SCIP upload in CI for precise refs.
- **Effort:** **Medium to large** (weeks to a few months) if built from scratch; **small** if you *wrap* Graphify or Serena and only write the merge layer (days to a week). Maintenance of language resolution is the long-term cost.
- **Risks:** Duplicate a crowded field; INFERRED edge noise; license traps (GitNexus is noncommercial; Serena’s app is GPL). Merge keys will be messy (macro-generated names).
- **Recommendation:** Do not build extractors in-house first. Prototype a merge of Design A with an off-the-shelf graph (Graphify is Apache-2.0 and already has `cargo_introspect` / `scip_ingest`) or with Serena for live LSP. Only write your own indexer if those joins are clearly insufficient.

### Design C — PageIndex-style hierarchical index over docs and specs

- **Scope:** ADRs, RFCs, design docs, long PDFs, maybe generated OpenAPI narrative — **not** the domain model.
- **Inputs:** `docs/`, architecture decision records, maybe exported Graphify `GRAPH_REPORT.md`.
- **Outputs:** A ToC JSON (titles, summaries, page/section ranges, ids) plus a tool: `search_docs(question) -> node_ids -> section text`. Local, no Cloud requirement if you stay on Markdown.
- **Update strategy:** Rebuild when docs change (cheap for Markdown; PageIndex-like LLM summaries add a small per-page cost if you want summaries). Do not use this for types.
- **Effort:** **Small** for Markdown-only (a few days: heading tree + summaries optional + one MCP tool). **Medium** if you need PDF layout, citations, or visual pages (or just call PageIndex, MIT, for PDFs).
- **Risks:** Overlap with `llms.txt` / `AGENTS.md`. Stale summaries if docs move. Agents may not need it if docs are short.
- **Recommendation:** Adopt PageIndex (or a thin Markdown ToC) when the prose corpus is actually long. It is complementary, not competitive, with Design A.

---

## 7. Recommendation

1. **Build Design A first** (`triad context` + sliced MCP). It is the highest uniqueness, lowest cost, and the only approach that can be *exactly* right for Triad-shaped projects.
2. **Use, don’t clone, general tools** for the rest: agentic grep (already in Claude Code / Cursor), Serena or SCIP/LSP for symbol truth, and optionally Graphify (Apache-2.0) if you want a static implementation graph. Read licenses before adopting GitNexus (noncommercial) or Serena (GPL app).
3. **Add Design C only when docs are long enough** that a ToC would help; use PageIndex for PDFs rather than reimplementing it.
4. **Revisit Design B** as a thin merge layer after A is in daily agent use and you can point to questions A cannot answer.

Uncertainty to keep in mind: I did not run Graphify or PageIndex on TriadJS. Graphify’s code-intelligence claim is a 6-question internal study. PageIndex’s headline accuracy is financial-document QA. Frontier agents are already strong at grep, so a new tool has to be obviously better on a few query types or it will sit unused. A typed domain dump is the rare case where that bar is easy to clear.
