// HC-EXP-14: argument count is checked against the declaration.
I64i Add(I64i a, I64i b);
I64i Def(I64i a, I64i b=5);
U0 Tweak() {
    Add(1);
    Def(1,2,3);
}
