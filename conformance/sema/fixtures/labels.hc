// HC-STM-19: duplicate goto labels and goto to an undefined label.
I64i F() {
    dup:
    dup:
    goto nowhere;
    return 0;
}
