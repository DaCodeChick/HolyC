// T12 (HC-TYP-19): arrays are not allowed in function args
// (`Compiler/PrsVar.HC`:257). The conforming alternative is `U8 *arr`.
// Parse-only: the array dimension on the parameter is the diagnostic
// ("No arrays in fun args at ", HC-D030).
U0 T12(U8 arr[10])
{
}
