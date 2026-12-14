// HC-FUN-21: falling off the end of a value-returning function yields
// an undefined value and raises no diagnostic; returning a value from a
// no-value function is likewise silent. The run must be clean.
I64i Val(I64i seed) {
    I64i x;
    x = seed + 1;
    return x;
}
I64i NoRet(I64i s) {
    I64i y;
    y = s;
}
U0 NoVal() {
    return 7;
}
U0 Fall() {
    I64i y;
    y = Val(1);
    Val(y);
    NoRet(3);
}
