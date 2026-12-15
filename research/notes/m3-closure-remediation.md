# M3 closure remediation — findings N-1…N-4 and observations O-2…O-9

**Baseline**: `0599b3a` ("Remediate M3 execution audit findings"), which the
independent closure audit graded **CONDITIONAL PASS** with all 406 of its
tests reproducing. This document records the targeted corrections that close
the audit's four numbered findings and seven observations. Scope discipline:
**no M4 work, no unrelated architectural rewrite, no new direct dependencies**
(the N-4 platform lookup is a small hand-rolled FFI declaration, not a crate).

**Provenance note**: the closure audit's own report text was not recoverable
from this machine at remediation time (its probe files are, in
`~/Documents/haudit/`); the observation dispositions below are derived from
those probes, the working ledger (`m3-closure-ledger.md`, written while the
audit items were fresh), direct code inspection, and — where the observations
concern language behavior — the pinned reference sources.

All changes are **uncommitted**, pending owner review.

---

## 1. N-1 — HC-C013 bypass via address materialization

**Finding**: the external-variadic-ABI restriction (HC-C013) could be evaded:
`I64i (*fp)(U8*, ...) = printf; fp(...)` executed the real libc `printf`
through the platform symbol lookup.

**Root cause**: the bodyless-function `FuncAddr` lane in MIR lowering
hardcoded `CallTarget::Extern(name, false)` — the address form dropped the
declaration's real variadic flag, so the indirect call through the pointer
took the ordinary (non-variadic) wire and reached dlsym.

**Fix** (`crates/holyc-mir/src/lower.rs`): the `FuncAddr` lane now reads
`analysis.functions()[f].variadic` — the declaration's actual ABI information,
never a hardcoded flag — and

- rejects the *use* of a user-declared variadic extern with HC-C013 **at the
  address site** (materializing the address is the same unsupported use as
  calling it; the host services `Print`/`PutChars` keep the documented
  internal convention and remain exempt), and
- passes the real flag through `CallTarget::Extern(name, variadic)` for every
  allowed form.

The HC-C013 message/condition wording was widened from "calling" to "using"
to cover both sites honestly.

**Preserved forms** (auditor's own probes re-run): `fp = tgt` for a
user-defined HolyC variadic function (the indirect call rides the uniform
wire — `s=7`), `abs`/`puts` (ordinary non-variadic externs) still resolve
through the platform lookup, and direct calls keep their existing HC-C013.
Alternate materialization paths (function-returning-pointer, casts, global
initializers) were probed: they either do not parse or are rejected upstream —
no remaining bypass found.

**Regressions**: `variadic_extern_address_is_rejected`,
`valid_function_pointer_forms_preserved` (`crates/holyc/tests/exec_jit.rs`).

## 2. N-2 — local array initializers (HC-C012 misuse) and the static-storage lane

**Finding**: `I64i a[3]={1,2,3};` inside a function failed with HC-C012 —
an internal lowering-invariant diagnostic — and the audit required the
behavior be derived from the pinned reference sources, not assumed C
semantics, with HC-C012 remaining an internal-only diagnostic.

**Reference evidence (both pinned references, identical lanes)**:

- The local-declaration lane parses `=` with a **single expression**
  (TempleOS `Compiler/PrsVar.HC`, `PRS1B_LOCAL_VAR`; ZealOS
  `src/Compiler/ParseVar.ZC`, same code) — and `{` is not an expression
  token in either reference's expression parser. **Brace-list initialization
  of an automatic local is not a HolyC language form.**
- The static-storage lane (globals, statics, class members —
  `PrsVarInit2`) *does* take brace lists: element-wise constant-folded
  items, each stored at the element's declared width (truncation on store);
  an unspecified `[]` dimension is **inferred by counting the initializer's
  items**; a fixed dimension consumes **exactly** that many items (a short
  list falls into the expression parser at `}` — an error; an excess list
  leaves tokens the declaration cannot consume — an error); nested lists
  recurse; strings into `U8` arrays are special-cased.

**Disposition — locals (language rule)**: new **HC-D071 `LocalInitList`**
(Language, Error): a brace-list initializer on a non-static local is
rejected at the initializer's span. The analyzer keeps walking (controlled,
not a panic), and HC-C012 is never emitted for this shape again — it stays
exactly what its registry condition says: an internal lowering-invariant
violation.

**Disposition — static-storage lane (feature, completed)**: the M3 constant
lane now implements the reference semantics:

- **Dimension inference**: `I64i a[]={1,2,3};` — the single `[]` dimension
  takes the item count at declaration time (sema `decl_ty`), so every
  downstream lane sees a concrete type. Globals and static locals.
- **Count check**: new **HC-D072 `InitializerCountMismatch`** — the leaf
  count must equal the declared element count exactly; a mismatch is
  diagnosed and the storage is zeroed (never partially filled — this also
  closes a pre-existing defect where `I64i a[3]={1};` left the tail with
  unzeroed storage garbage).
- **Nested aggregates**: nested lists flatten row-major to the declared
  element count (`I64i m[2][2]={{1,2},{3,4}};` works end to end).
- **Widths/signedness and int/float elements**: every constant word is
  normalized to the declared element class (an integer constant into a
  float element becomes the converted float word; a float constant into an
  integer element truncates toward zero), and serialization writes each
  word at the **leaf** element's width (`U8 b[4]={9,200,7,6};` stores four
  single bytes; `I8i c[2]={-1,127};` round-trips signedness). The
  reference stores raw folded bits truncated to the element size; ours
  normalizes by the element's declared class — a recorded, deliberate
  divergence (a raw-bits artifact of the reference's byte-copy
  implementation, not a language guarantee).
- **Static locals** now share the same initializer lane as globals
  (`static I64i s[]={7,8};` inside a function works; brace lists are legal
  on statics — the reference's static-local lane takes them too).
- **Non-constant initializers** keep the recorded M3 limitation (HC-C010 +
  zero): the reference's static-storage lane is a compile-time-fold lane,
  and the runtime-initializer story belongs to a later milestone.

**Defects found and fixed on the way** (all pinned by tests):

1. Multidimensional **row decay**: an array-typed index result
   (`m[0]` of `m[2][2]`) now evaluates to its row address instead of loading
   the first element (the pointer-representation rule: an array's value
   form is its storage address).
2. Multidimensional **row stride**: `index_addr` steps the *base's* element
   (the whole row), not the innermost element — `m[1][0]` previously read
   the wrong row.
3. **Nested serialization width**: the data-section initializer width
   recurses to the leaf element (an array of `U8[2]` previously serialized
   two bytes per single byte).

**Regressions**: `local_brace_init_is_a_language_rejection` (asserts HC-D071
*and* the absence of HC-C012), `static_array_initializer_lanes`,
`initializer_count_mismatch_rejected`, `static_local_array_initializer`
(exec_jit); `initializer_count_mismatch_is_rejected` (holyc-mir lower suite);
`local_init_list_trigger` (diag_triggers); matrix dispositions updated.

**Out of scope, recorded**: `U8 s[]="hi";` (dimension inference from a
string literal) stays on the existing recorded-limitation lane — string
terminator semantics are a separate compatibility area.

## 3. N-3 — the public MIR verifier is total over malformed input

**Finding**: `verify()` panicked on literally-constructed malformed modules
(out-of-range entry blocks, dangling type identities, foreign builder
contexts) instead of returning structured verification errors.

**Fix** (`crates/holyc-mir/src/ty.rs`, `verify.rs`):

- New `TypeCtx::try_get(id) -> Option<&MirType>` — the checked counterpart
  of the panicking `get`.
- The verifier now *reports*, as structured findings: a dangling return-type
  identity; an entry block beyond the block table (the reachability walk is
  skipped for that function rather than indexing out of bounds); register
  uses and terminator uses beyond the register table (previously silently
  skipped); and dangling type identities across params/vregs/instruction
  results (a deduplicated pre-pass). Switch lanes and the return-shape check
  route through `try_get`.
- The related identity-lookup paths were audited for the same unchecked
  pattern; the verifier is now the only consumer of `get` where an index is
  already range-checked by construction.

**Regressions**: `crates/holyc-mir/tests/verify_malformed.rs` (4 tests:
clean control, entry-block-beyond-table, wholesale-swapped type table,
register-beyond-table). The auditor's own malformed-module crates now return
structured findings instead of panicking.

## 4. N-4 — unresolved external symbols

**Finding**: `extern I64i nosuchfn(I64i); nosuchfn(1);` panicked inside
cranelift-jit's relocation path (`can't resolve symbol`, exit 101).

**Fix**:

- `holyc-codegen` now exposes the extern symbols the emitted code actually
  **references** — `Lowered::required_externs` (name + first-use span),
  recorded at both call sites and address-materialization sites. An unused
  declaration is not required and stays legal. (`Span` is re-exported from
  `holyc-mir` so the codegen layer names it without a forbidden direct
  dependency on the frontend crate — the layering test is untouched.)
- The JIT session pre-resolves every required extern **before**
  `finalize_definitions`: host services are already registered in the symbol
  table; the rest go through the platform dynamic linker — the same lookup
  the JIT's own fallback performs at relocation time, queried up front. The
  lookup is a small documented FFI declaration (`dlsym` with the platform's
  default-handle sentinel); no new dependency, and the platform lookup
  itself is preserved (nothing is intercepted or replaced).
- An unavailable symbol fails the run with a **controlled** error naming the
  symbol and its first-use span (`file:line:col — first use`) — never a
  caught panic, never a substituted null address.

**Regressions**: `unresolved_extern_is_controlled` (asserts the fatal names
the symbol), `unused_extern_declarations_stay_legal` (unused declarations
plus a resolvable extern both still run).

## 5. Observations

- **O-2 (scale probe)**: recorded, bounded and realistic — a 2000-case
  `switch` dispatch (`mblocks.hc`, generated): correct result; debug
  3.0 s, release 0.34 s at N=2000; the superlinear trend (500→0.26 s,
  1000→0.84 s, 4000→11.3 s debug; 500→0.046 s, 1000→0.098 s,
  4000→1.21 s release) is recorded as a measurement, not a defect claim.
  The auditor's linear-chain probes (`big.hc`, `big100k.hc`) were also
  re-run (entry mismatch is the expected outcome for those files — they
  define no `P`). Optimizing scale is future work; nothing in M3's
  acceptance depends on it.
- **O-4 (mixed scalar/pointer subtraction)**: reference evidence found —
  the reference's binary-op lowering (`PrsAddOp`) converts to element units
  **only** for pointer−pointer subtraction (both operands pointer-shaped);
  a scalar−pointer mixture is raw address-embedded arithmetic in the
  reference too, and the element value `p[3]` carries no recoverable
  address, so no elementwise result is derivable in either implementation.
  Our behavior is recorded (address-embedded, excluded from pinned
  expectations — matching the M3 remediation record, whose wording was
  sharpened); the well-defined pointer−pointer form is now pinned:
  `(p+3)-p` → 3 (`pointer_difference_is_elementwise`).
- **O-5 (Rosetta wording)**: harmonized — every verification claim now uses
  one phrase: "x86-64 **via Rosetta 2** (not native x86-64 hardware)".
- **O-6 (self-hosting terminology)**: recorded in the roadmap — **Stage 0**
  is the Rust-hosted compiler; the first HolyC-hosted compiler would itself
  be built by Stage 0; only later stages self-compile. Long-term direction,
  not a claim; no milestone depends on it.
- **O-7 / O-9 (doc consistency)**: the duplicate rule number in `01` §8.1
  (a stray second "8." — now "10.") is fixed; the stale "uncommitted"
  claims now name the commits they landed as (`48960b8`, `0599b3a`); the
  verification counts in this document are the real ones from the battery
  below.
- **O-8 (host-service return ABI)**: the reference declares the print
  service `U0` (`Kernel/KernelC.HH`), so a `U0` call in a value position is
  untyped there; our compiler already fixes the value at **0** (the
  lowering's defined value, never an undefined register). The choice is now
  recorded and pinned end to end, including the auditor's nested shape
  (`void_call_value_is_zero`): a host-service call feeding a variadic
  parameter's arithmetic yields the defined 0 with no diagnostic.

## 6. Acceptance battery (all executed, this tree)

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo check --workspace --all-targets --locked` | clean |
| `cargo test --workspace --locked` (debug) | **422 passed, 0 failed** |
| `cargo test --release --workspace --locked` | **422 passed, 0 failed** |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 0 warnings |
| `cargo doc --workspace --no-deps` (+ `--document-private-items`, `-D warnings`) | 0 warnings |
| `arch -x86_64 cargo test --workspace --locked` (**via Rosetta 2** — not native x86-64 hardware) | **422 passed, 0 failed** |
| Conformance exec lane | 7 pass / 0 fail / 10 skipped (T5 deferred; unit/diag need `--parse-only`) |
| Conformance parse-only lane | 9 pass / 0 fail |
| Conformance `conformance/sema` | 24 pass / 0 fail |
| Conformance `conformance/selftest` | 3 pass / 0 fail |
| CLI lanes (`--jit --entry`, `--sema`, `--parse-only`) | behave as recorded |
| `scripts/check-final-newline.sh` | ok (239 text files) |
| Closure probe battery (`~/Documents/haudit`, debug + release) | all behave as recorded; the only build-dependent outputs are the two probes that read **uninitialized locals** (`ptr3.hc`, `t7dot.hc` — indeterminate by design, matching the references' uninitialized locals; the conformance fixtures initialize their variables) |

Test-count trajectory: 406 (closure-audit baseline) → **422** (+16 closure
regression tests: 10 exec_jit, 1 holyc-mir lower, 1 diag_triggers, 4
verify_malformed).

## 7. Remaining limitations (unchanged, plus this round's additions)

Carried from `m3-audit-remediation.md` §6 (host `Print` formatter subset;
non-constant global initializers; hardware traps for runtime arithmetic
faults; the 127-argument variadic bound; JIT without `is_pic` until M5;
T5's union-view gap; x86-64 only via Rosetta 2), plus:

- `U8 s[]="hi";` — dimension inference from a string literal stays on the
  recorded-limitation lane (string-terminator semantics undecided).
- Element-class normalization of constant words diverges deliberately from
  the reference's raw-bits storage (recorded in §2).
- Many-block compile-time scaling is superlinear (measured, O-2) — a future
  optimization target, not an acceptance dependency.

## 8. Explicit non-scope

No M4 (try/catch stays a controlled failure), no AOT, no self-hosting
(Stage terminology is direction only), no multiple inheritance, no C
variadic-ABI materialization (HC-C013 stands; the owner ruling is
unchanged), no new direct dependencies, no reference-file modifications
(both reference repos verified untouched), and the immutable conformance
corpus is unchanged.
