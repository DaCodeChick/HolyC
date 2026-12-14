// T15 (HC-TYP-08): only one base class is allowed. The reference triggers
// "Only one base class allowed at this time at " on a second base after a
// comma (`Compiler/PrsStmt.HC`:48–49), so this manifest uses the comma form
// that actually reaches that check.
//
// Corpus note: the research corpus's T15 fixture spells the second base with
// `:` (`class C : B : A`). Per the reference that form never reaches the :49
// comma check — it fails earlier in the member list with "Expecting type at "
// (HC-D034). Recorded in research/notes/m1-implementation.md (the corpus is
// not edited).
class A { U8 a; };
class B { U8 b; };
class C : A, B { U8 c; };
