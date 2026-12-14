// HC-EXP-12/13: lvalue and addressability.
I64i g;
U0 Bad() {
    5 = 3;
    &10;
    g[0];
}
