# 09 — Exception handling and reflection

## 9.1 Exception handling

### 9.1.1 `throw`

**Verified** (`Kernel/KExcept.HC` lines ~85–110):
```
U0 throw(I64 ch=0,Bool no_log=FALSE)
{
  CExcept *tmpt=Fs->last_except;
  Bool was_raw;
  I64 i;
  Fs->except_ch=ch;
  for (i=0;i<TASK_EXCEPT_CALLERS;i++)
    Fs->except_callers[i]=Caller(i+1);
  Fs->except_rbp=GetRBP;
  Fs->catch_except=FALSE;
  if (!no_log)
    AdamLog("Except:%c:%p:%p:%p:%p:%p:%p\n",ch,...);
  while (Fs->next_except!=&Fs->next_except) {
    TestExcept;
    if (Fs->catch_except)
      TakeExcept;
    SetRBP(Fs->except_rbp);
    tmpt=Fs->last_except;
    QueRem(tmpt);
    Free(tmpt);
  }
  was_raw=Raw(ON);
  PutExcept(FALSE);
  Panic("Unhandled Exception");
  Raw(was_raw);
}
```

**Verified** (`Doc/HolyC.DD`): "throw is a function with an 8-byte or less char arg. The
char string passed in throw() can be accessed from within a catch{} using the
Fs->except_ch. Within a catch {} blk, set the var Fs->catch_except to TRUE if you want
to terminate the search for a hndlr. Use PutExcept() as a hndlr, if you like."

### 9.1.2 `try` / `catch`

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsTryBlk()`, lines ~830–880):
- `try { ... } catch { ... }` — the try block is wrapped with a `SysTry()` call that
  pushes an exception handler onto the task's exception stack.
- The catch block is called if the try block throws.
- The `Fs->catch_except` variable is set to TRUE inside the catch block to terminate
  the search for a handler.
- The `try`/`catch` mechanism forces all local vars to `noreg` (`cc->flags|=CCF_NO_REG_OPT`).

**Verified** (`Demo/Exceptions.HC`):
```
U0 D2()
{
  "D2\n";
  try {
    D1;
    if (Prompt(4)) throw('Point4');
  } catch {
    "D2 hndlr\n"
	  "Ch:%c:%P\n",Fs->except_ch,Fs->except_callers[0];
    if (Fs->except_ch=='Point1') {
      "Caught in D2\n";
      Fs->catch_except=TRUE;
    }
  }
}
```

### 9.1.3 `SysTry` / `SysUntry`

**Source-derived** (`Kernel/KExcept.HC` lines ~60–80):
```
U0 SysTry(U8 *catch_start,U8 *untry_start)
{
  I64 *rbp=GetRBP;
  CExcept *tmpt=MAlloc(sizeof(CExcept));
  tmpt->hndlr_catch=catch_start;
  tmpt->hndlr_untry=untry_start;
  tmpt->rsp=rbp(U8 *)+sizeof(CTryStk);
  tmpt->rbp=*rbp;
  tmpt->rflags=GetRFlags;
  SaveExceptRegs(tmpt);
  QueIns(tmpt,Fs->last_except);
}

U0 SysUntry()
{
  CExcept *tmpt=Fs->last_except;
  QueRem(tmpt);
  Free(tmpt);
}
```

**Verified** (`Kernel/KExcept.HC` lines ~140–160):
```
U0 PutExcept(Bool catch_it=TRUE)
{
  "Except:%c:",Fs->except_ch;
  "%P:%P:%P:%P:%P:%P\n",Fs->except_callers[0],...);
  Fs->catch_except=catch_it;
}
```

### 9.1.4 `Caller()`

**Verified** (`Kernel/KExcept.HC` line ~92):
```
Fs->except_callers[i]=Caller(i+1);
```

`Caller(i)` returns the i-th caller's return address (or function address).

### 9.1.5 `TestExcept` / `TakeExcept`

**Source-derived** (`Kernel/KExcept.HC` lines ~10–50):
- `TestExcept` — restores the saved registers (RBP, RSI, RDI, R10, R11, R12, R13, R14,
  R15, RFLAGS) from the `CExcept` struct and jumps to `hndlr_catch`.
- `TakeExcept` — restores the saved RSP from the `CExcept` struct and jumps to
  `hndlr_untry`.

### 9.1.6 Exception flags

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsTryBlk()`, lines ~830–880):
- `try`/`catch` forces all local vars to `noreg` (`cc->flags|=CCF_NO_REG_OPT`). This is
  a TODO in the source (`Compiler/PrsStmt.HC` line ~852): "Currently no reg vars in
  funs with try/catch". The `interrupt` flag is NOT automatically set on try/catch
  functions — it is set by the `interrupt` keyword only.

### 9.1.7 `Break()`

**Source-derived** (`Kernel/KExcept.HC` lines ~120–160):
- `Break()` — sends `<CTRL-ALT-c>`. If the task has the `TASKf_BREAK_TO_SHIFT_ESC`
  flag set, it sends a `Msg(MSG_KEY_DOWN,CH_SHIFT_ESC,0x20100000201)`. Otherwise it
  throws `'Break'`.

## 9.2 Reflection

### 9.2.1 `ClassRep` and `ClassRepD`

**Source-derived** (`Adam/ADbg.HC` lines ~1–180):
- `ClassRep(U8 *_d,U8 *class_name=lastclass, ...)` — dumps the class instance as a
  `.DD` doc.
- `ClassRepD(U8 *_d,U8 *class_name=lastclass, ...)` — dumps the class instance as a
  doc with depth control.
- `ClassRep2(CDoc *doc,U8 *_d,U8 *class_name=lastclass, ...)` — the underlying
  implementation.
- Uses `lastclass` as the default argument (the class name of the previous argument).

**Verified** (`Doc/HolyC.DD`): "lastclass is the class name of the prev arg. See
Demo/LastClass.HC, ClassRep(), DocForm() and Demo/Dsk/BlkDevRep.HC."

### 9.2.2 `DocForm`

**Source-derived** (`Adam/DolDoc/DocForm.HC` lines ~209–240):
- `DocForm(U8 *_d,U8 *class_name=lastclass, ...)` — renders the class as a doc.

### 9.2.3 `MemberMetaData`

**Source-derived** (`Compiler/LexLib.HC` lines ~28–60):
- `MemberMetaData(U8 *needle_str,CMemberLst *haystack_member_lst)` — finds meta data
  by name and returns the user_data.
- `MemberMetaFind(U8 *needle_str,CMemberLst *haystack_member_lst)` — finds meta data
  by name and returns the `CMemberLstMeta` struct.

### 9.2.4 `MemberFind`

**Source-derived** (`Compiler/LexLib.HC` lines ~28–60):
- `MemberFind(U8 *needle_str,CHashClass *haystack_class)` — finds a member by name in
  the class (and its base class).

### 9.2.5 `sizeof` and `offset`

**Verified** (`Compiler/PrsExp.HC` lines ~303–381):
- `sizeof(classname)` — size of the class in bytes.
- `sizeof(classname.member)` — size of the member.
- `offset(classname.member)` — offset of the member in the class.
- `sizeof()` accepts multiple levels of member vars (the `while (Lex(cc)=='.')` loop).
  `offset()` also accepts multiple levels (the `do { ... } while (Lex(cc)=='.')` loop).

### 9.2.6 `$$` in classes

**Source-derived** (`Compiler/PrsVar.HC` lines ~430–460):
- `$$=` sets the current member offset.
- The offset can be a constant expression (e.g. `$$=-16;`, `$$=$$+256;`).
- The class can have negative offsets (via `neg_offset`) to allow members to be
  placed before offset 0.

### 9.2.7 `#help_index` and `#help_file`

**Source-derived** (`Compiler/Lex.HC` lines ~1036–1045):
- `#help_index "..."` — sets the help index string for the file.
- `#help_file "..."` — registers a help file (extension defaulted to `.DD`).

## 9.3 Undocumented behaviors

- The `try`/`catch` mechanism forces all local vars to `noreg` (`cc->flags|=CCF_NO_REG_OPT`).
- The `throw()` function can take an 8-byte or less char argument (like `PutChars()`).
- The `Fs->catch_except` variable is set to TRUE inside the catch block to terminate
  the search for a handler.
- The `Caller()` function returns the i-th caller's return address (or function
  address).
- `MemberMetaData()` and `MemberMetaFind()` are exposed as part of the reflection
  API (used by `ClassRep` and `DocForm`).
