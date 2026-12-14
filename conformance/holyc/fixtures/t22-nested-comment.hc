// T22 (HC-LEX-06a): block comments nest in HolyC (a depth counter in
// `Compiler/Lex.HC` ~1121–1143); C does not nest them. Parse-only: the whole
// span is one comment and the declaration after it parses cleanly.
/* outer /* inner */ still comment */ I64 x;
