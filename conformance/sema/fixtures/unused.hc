// HC-ERR-02 / no_warn: unused local warning and suppression (exit 0).
I64i F() {
    I64i a;
    I64i b=1;
    no_warn a;
    return b;
}
