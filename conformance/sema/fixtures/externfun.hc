// HC-EXP: address-of an extern function.
extern I64i HostFn();
U0 F() {
    &HostFn;
}
