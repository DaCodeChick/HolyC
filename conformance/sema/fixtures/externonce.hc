// HC-FUN-13: each symbol may be extern'd only once; a second
// extern-family declaration is a redefinition. extern-then-define is
// the fulfilled forward reference (clean for Bar).
extern I64i Foo();
extern I64i Foo();
extern I64i Bar();
public I64i Bar() { return 1; }
