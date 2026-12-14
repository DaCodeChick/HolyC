// HC-TYP-12: sizeof of an array instance expression covers the whole
// array (element size x dimension); clean run.
class Row { I64i v[4]; };
Row r;
I64i arr[3];
U0 f() {
    sizeof(Row.v);
    sizeof(r.v);
    sizeof(arr);
    return 0;
}
