// HC-STM: duplicate and undefined goto labels.
I64i F() {
    dup:
    dup:
    goto nowhere;
    return 0;
}
