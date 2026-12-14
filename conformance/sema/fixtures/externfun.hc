// HC-EXP-13: &x requires an addressable object; a function symbol is
// not an addressable object here.
extern I64i Bar();
U0 f() {
    I64i v;
    &v;
    &Bar;
}
