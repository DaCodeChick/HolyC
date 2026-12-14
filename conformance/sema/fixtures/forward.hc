// HC-FUN-04: recursion is fine; a call to a not-yet-declared function
// at global scope follows the forward-reference rule.
U0 F() {
    Later();
}
I64i Later() { return 1; }
I64i Rec(I64i n) {
    if (n) {
        return Rec(n-1);
    }
    return 0;
}
