# 08 — Compile-time execution and interactive compilation

## 8.1 `#exe {}` blocks

**Verified** (`Doc/HolyC.DD`): "With the #exe{} feature in your src code, you can
place programs that insert text into the stream of code being compiled. See #exe {}
for an example where the date/time and compile-time prompting for cfguration data is
placed into a program. StreamPrint() places text into a src program stream following
the conclusion of the #exe{} blk."

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsStreamBlk()`, lines ~830–850):
- `#exe { ... }` executes the body at compile time as a `CmdLine` — the body is parsed
  and executed as if typed on the compiler's command line.
- `StreamPrint()` inside the body injects text into the stream of code being compiled.
- The `StreamBlk` is later `LexIncludeStr()`-ed into the stream.
- The `#exe` block sees a hash table that is reset to `Fs->hash_table` for locals,
  with `htc->next` pointing at the caller's context.

**Verified** (`Compiler/CMisc.HC`):
```
U0 StreamPrint(U8 *fmt,...)
{
  U8 *buf=StrPrintJoin(NULL,fmt,argc,argv),*st;
  CCmpCtrl *cc=Fs->last_cc;
  CStreamBlk *tmpe=cc->last_stream_blk;
  if (tmpe!=&cc->next_stream_blk) {
    st=MStrPrint("%s%s",tmpe->body,buf);
    Free(tmpe->body);
    tmpe->body=st;
  } else
    PrintErr("No exe{} blk\n");
  Free(buf);
}
```

**Verified** (`Compiler/CMisc.HC`):
```
U0 StreamDir()
{
  U8 *dirname;
  if (dirname=DirFile(Fs->last_cc->lex_include_stk->full_name)) {
    StreamPrint("\"%s\"",dirname);
    Free(dirname);
  }
}
```

**Verified** (`Doc/PreProcessor.DD`): "Put an extra semicolon #exe {Cd("DirName");;} in
case a #include follows."

## 8.2 `Option()` and `GetOption()`

**Source-derived** (`Compiler/CMisc.HC` lines ~1–10):
```
Bool Option(I64 num,Bool val)
{
  return BEqu(&Fs->last_cc->opts,num,val);
}

Bool GetOption(I64 num)
{
  return Bt(&Fs->last_cc->opts,num);
}
```

**Verified** (`Doc/Options.DD`; `Kernel/KernelA.HH` lines ~1546–1560):
| Option | Effect |
|--------|--------|
| `OPTf_ECHO` | Displays text as it is being compiled |
| `OPTf_TRACE` | Displays assembly code output from compiler |
| `OPTf_WARN_UNUSED_VAR` | Warns if a var is unused (applied to functions) |
| `OPTf_WARN_PAREN` | Warns if unnecessary parentheses |
| `OPTf_WARN_DUP_TYPES` | Warns if duplicate local var type statements |
| `OPTf_WARN_HEADER_MISMATCH` | Warns if fun header does not match |
| `OPTf_EXTERNS_TO_IMPORTS` | Treats `_extern` as `_import` and `extern` as `import` |
| `OPTf_KEEP_PRIVATE` | Allows the same header to act as `extern`s when compiling itself and `import`s when compiled by AOT modules |
| `OPTf_NO_REG_VAR` | Forces all function local vars to the stk not regs |
| `OPTf_GLBLS_ON_DATA_HEAP` | Places global vars on the data heap (otherwise code heap) |
| `OPTf_NO_BUILTIN_CONST` | Disables 10-byte float consts for `pi`, `log2_10`, `log10_2`, `loge_2` |
| `OPTf_USE_IMM64` | (not completely implemented) |

**Verified** (`Doc/Options.DD`): "Use Option(). You might need to do #exe {Option();}."

## 8.3 `PassTrace()` and `Trace()` and `Echo()`

**Source-derived** (`Compiler/CMisc.HC` lines ~20–30):
```
I64 PassTrace(I64 i=0b10001111101)
{
  I64 old=Fs->last_cc->pass_trace;
  if (i) Fs->last_cc->saved_pass_trace=i;
  Fs->last_cc->pass_trace=i;
  return old;
}

Bool Trace(Bool val=ON)
{
  return Option(OPTf_TRACE,val);
}

Bool Echo(Bool val)
{
  return Option(OPTf_ECHO,val);
}
```

## 8.4 `#exe` and the `CmdLine`

**Source-derived** (`Compiler/CMisc.HC`, `CmdLinePmt()`, lines ~70–90):
- `CmdLinePmt()` is the command-line prompt function.
- It reads user input via `GetStr()` and returns the input as a string with a trailing
  newline.
- The `#exe` block uses the `CmdLine` path to execute the body.

**Verified** (`Compiler/Lex.HC` lines ~230–245):
```
if (cc->flags & CCF_PMT) {
  Free(tmpf->buf);
  ptr=CmdLinePmt;
  if (StrCmp(ptr,"\n") && !cc->pmt_line++ && !StrCmp(ptr,"?\n") &&
      cc->flags & CCF_QUESTION_HELP) {
    Free(ptr);
    ptr=StrNew("Help;;\n");
  }
  tmpf->buf=tmpf->buf_ptr=tmpf->line_start=cc->cur_buf_ptr=ptr;
  goto lgc_start1;
}
```

## 8.5 JIT vs AOT

**Verified** (`Doc/Glossary.DD`):
- **AOT Compile Mode**: "Ahead-of-Time compiling is conventional compilation mode.
  Do not use AOT, use JIT compiling. In AOT mode, .PRJ files are compiled to .BIN
  files, skipping .OBJ files. After compiling, .BIN files are Load()ed. There is no
  main() routine. Instead, stmts outside functions are automatically executed upon
  loading. There is no way to unload except by killing the task. To invoke AOT Compile
  Mode, Cmp() is used. The Kernel module and compiler are made in AOT compiled mode."
- **JIT Compile Mode**: "In just-in-time mode, the compiler places code and data in
  memory alloced from the heap, incrementally, making them immediately ready for
  in-place execution. This mode is used during cmd line operations. When you #include a
  file, it is compiled function by function and code ends-up all over in the memory,
  at least in the first 2Gig of memory. The ExeFile() routine is the same as #include
  but can be used in programs. The ExePrint() routine will compile and run a string."

**Verified** (`Doc/Features.DD`): "64-bit compiler/assembler for HolyC. Truly compiles,
doesn't interpret. Just-in-Time and Ahead-of-Time compilation. With JIT, no need for
object or exe files."

**Source-derived** (`Compiler/CMain.HC`, `CmpJoin()`, lines ~35–150):
- In JIT mode, `CmpJoin()` compiles the statements into a code block and places the
  code in heap-allocated memory.
- In AOT mode, `CmpJoin()` compiles the statements into a code block and stores the
  code in a `CAOTBinBlk` (a 64KiB block of code).

## 8.6 `.PRJ` → `.BIN`

**Verified** (`Compiler/CMain.HC`, `Cmp()`, lines ~419–560):
- `Cmp()` compiles a `.PRJ` file to a `.BIN` file.
- The `.BIN` file has a 32-byte `CBinFile` header and a patch table trailing.
- The `.BIN` file signature is `BIN_SIGNATURE_VAL` = `'TOSB'`.
- The `.BIN` file has a `jmp` field, a `module_align_bits` field, a `reserved` field,
  a `bin_signature` field, and an `org` field.
- The patch table contains `IET_*` entries (see below).

**Verified** (`Kernel/KernelA.HH` lines ~383–431):
```
class CBinFile
{
  U16	jmp;
  U8	module_align_bits,
	reserved;
  U32	bin_signature;
  I64	org,
	patch_table_offset,
	file_size;
};
```

**Verified** (`Kernel/KernelA.HH` lines ~383–431):
```
#define IET_END			0
#define IET_REL_I0		2 //Fictitious
#define IET_IMM_U0		3 //Fictitious
#define IET_REL_I8		4
#define IET_IMM_U8		5
#define IET_REL_I16		6
#define IET_IMM_U16		7
#define IET_REL_I32		8
#define IET_IMM_U32		9
#define IET_REL_I64		10
#define IET_IMM_I64		11
#define IEF_IMM_NOT_REL	1
#define IET_REL32_EXPORT	16
#define IET_IMM32_EXPORT	17
#define IET_REL64_EXPORT	18 //Not implemented
#define IET_IMM64_EXPORT	19 //Not implemented
#define IET_ABS_ADDR		20
#define IET_CODE_HEAP		21 //Not really used
#define IET_ZEROED_CODE_HEAP	22 //Not really used
#define IET_DATA_HEAP		23
#define IET_ZEROED_DATA_HEAP	24 //Not really used
#define IET_MAIN			25
```

**Verified — patch-table record layout** (writer `Compiler/CMain.HC` `Cmp()`
~441–535; reader `Kernel/KLoad.HC` `LoadPass1`/`LoadPass2` ~67–178). The patch
table starts at `patch_table_offset` (= `sizeof(CBinFile)+aot_U8s`); each record
is `U8 type, U32 count-or-value, NUL-terminated name (may be empty), payload`:

| Type | Payload | Reader action |
|------|---------|---------------|
| `IET_ABS_ADDR` (20) | `U8 zero` + `count` × `U32` RIP offsets | pass1: `*(U32*)(module_base+rip) += module_base` |
| `IET_CODE_HEAP`/`ZEROED` (21/22) | `I32 size` + `count` × `U32` refs | pass1: alloc, `*(I32*)(base+rip) += ptr` |
| `IET_DATA_HEAP`/`ZEROED` (23/24) | `I64 size` + `count` × `U32` refs | pass1: alloc, `*(I64*)(base+rip) += ptr` |
| `IET_REL32/IMM32_EXPORT` (16/17) | name only | pass1: hash-add export (`val=rip+base` or `val=rip`) |
| `IET_REL_I0..IET_IMM_I64` (2–11) | import patch | pass1: `LoadOneImport()` (`Kernel/KLoad.HC` ~30–53: `REL_n` stores `i-ptr-n`, `IMM` stores `i`) |
| `IET_MAIN` (25) | — | pass2: `Call(rip+module_base)` |
| `IET_END` (0) | — | terminate |

Writer order: ABS_ADDR block first, then DATA_HEAP blocks, then **exports**, then
**imports**, then `IET_END`, then 16 zero pad bytes; total file size rounded up
to a multiple of 16 (`size=(sizeof(CBinFile)+aot_U8s+i+15)&-16`). Header fields:
`jmp=0xEB+256*(sizeof(CBinFile)-2)` (short jmp over the header),
`bin_signature='TOSB'`, `org` (INVALID_PTR ⇒ loader picks an aligned address;
`module_align=1<<module_align_bits`, minimum 16 when code/data heaps differ —
`Kernel/KLoad.HC` `Load()` ~194–220).

## 8.7 `Cmp()`, `CmpBuf()`, `CmpJoin()`

**Source-derived** (`Compiler/CMain.HC` lines ~419–560):
- `Cmp()` — the AOT compiler entry point. Takes a `.PRJ` file and produces a `.BIN`
  file.
- `CmpBuf()` — compiles a buffer in memory (used by `ExePutS()`).
- `CmpJoin()` — the main compilation driver. Called by `CmpBuf()` and `PrsStmt()`
  (for asm blocks).

## 8.8 `ExePrint()`, `ExeFile()`, `ExePutS()`

**Source-derived** (`Compiler/CMain.HC` lines ~571–629):
```
I64 ExePutS(U8 *buf,U8 *filename=NULL,
  I64 ccf_flags=0)
{
  I64 res;
  CCmpCtrl *cc;
  if (!filename)
    filename=blkdev.tmp_filename;
  cc=CmpCtrlNew(buf,ccf_flags|CCF_DONT_FREE_BUF,filename);
  if (Fs->last_cc!=&Fs->next_cc)
    cc->opts=Fs->last_cc->opts;
  QueIns(cc,Fs->last_cc);
  Lex(cc);
  res=ExeCmdLine(cc);
  QueRem(cc);
  if (okay)
    CmpCtrlDel(cc); //TODO: can crash
  return res;
}
```

**Verified** (`Doc/Glossary.DD`):
- `ExeFile()` — the same as `#include` but can be used in programs.
- `ExePrint()` — will compile and run a string.

## 8.9 `StreamExePrint()`

**Source-derived** (`Compiler/CMain.HC` lines ~673–689):
- `StreamExePrint()` — causes a value from the stream to be used in an `#exe{}` block.
- It is only allowed in AOT compiled `#exe{}` mode.

## 8.10 `LastFun()`

**Source-derived** (`Compiler/CMisc.HC` lines ~20–30):
- `LastFun()` — returns the last function defined (used by `RunFile`).
- `LastFun()` is implemented as an asm function that looks up `Fs->last_fun` and
  calls it with the given args.

## 8.11 `Cd()` and `__DIR__`

**Source-derived** (`Compiler/CMisc.HC`, `StreamDir()`, lines ~45–55):
- `StreamDir()` — prints the directory of the current file into the stream.
- `__DIR__` — a predefined identifier that expands to the directory of the current
  file.

## 8.12 Undocumented behaviors

- `StreamExePrint()` is only allowed in AOT compiled `#exe{}` mode — the doc does
  not mention this restriction.
- `StreamDir()` is used by the `__DIR__` predefined identifier.
- The `#exe` block sees a hash table that is reset to `Fs->hash_table` for locals,
  with `htc->next` pointing at the caller's context.
