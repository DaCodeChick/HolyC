use std::arch::global_asm;
global_asm!(r#"
.text
.globl _gg_hello
_gg_hello:
    mov w0, #42
    ret
"#);
unsafe extern "C" { fn gg_hello() -> i32; }
fn main() { println!("{}", unsafe { gg_hello() }); }
