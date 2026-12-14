// HC-FUN-03: default arguments — defaults need not be trailing and
// empty argument slots take the defaults. Clean run.
I64i Test(I64i i=4, I64i j, I64i k=5) { return i + j + k; }
U0 f() {
    Test(,3);
    Test(1,2);
    Test(1,2,3);
    return 0;
}
