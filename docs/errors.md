# TechScript 2.x Error & Warning Reference

Every diagnostic emitted by the TechScript compiler, bytecode VM, and CLI carries a structured code.

---

## Lexer Errors (`E0001` – `E0099`)

| Code | Meaning |
| :--- | :--- |
| `E0001` | Unexpected character in source file (e.g., `@`). |
| `E0010` | Trailing underscore in numeric literal (e.g., `42_`). |
| `E0011` | Empty numeric literal after base prefix (e.g., `0x`). |
| `E0012` | Invalid digit for numeric base (e.g., `0b102`). |
| `E0013` | Integer literal is out of range for 64-bit signed integer (`i64`). |
| `E0021` | Unterminated string literal, trailing backslash escape, or unclosed `{` in f-string (hint: escape literal braces as `\{` or `{{`). |

---

## Parser Errors (`E0100` – `E0299`)

| Code | Meaning |
| :--- | :--- |
| `E0100` | Expected expression or unexpected token in statement. |
| `E0101` | Expected identifier. |
| `E0104` | Expected block opener (`{` or `:`). |
| `E0105` | Expected block terminator (`end` or `}`). |
| `E0107` | Expected statement terminator (newline or semicolon). |
| `E0113` | Invalid assignment target (e.g., `42 = x`). |

---

## Semantic Errors (`E0300` – `E0399`)

| Code | Meaning |
| :--- | :--- |
| `E0300` | Undefined variable or symbol used before declaration. |
| `E0301` | Duplicate declaration in the same scope. |
| `E0302` | Cannot reassign a `constant` / `const` binding. |
| `E0303` | Variable used before assignment. |
| `E0310` | Too few arguments passed to function call. |
| `E0311` | Too many arguments passed to function call. |
| `E0312` | `return` / `send` used outside a function body. |
| `E0313` | Mixed top-level statements with an explicit `main` entry. |
| `E0320` | `self` used outside a method declaration. |
| `E0340` | Module not found — cannot resolve `use` / `import` path. |
| `E0350` | Cannot export a non-exportable declaration. |

---

## DSL Validation Errors (`E0400` – `E0499`)

| Code | Meaning |
| :--- | :--- |
| `E0400` | Duplicate property in a WebForge/AppForge DSL block. |
| `E0401` | Unknown property for the DSL block type. |
| `E0402` | Missing required property in a DSL block. |
| `E0403` | Invalid nested DSL block. |

---

## Runtime & VM Errors (`E1000` – `E1999`)

| Code | Meaning |
| :--- | :--- |
| `E1010` | Division or modulo by zero (`VMError::DivisionByZero`). |
| `E1011` | Type error in operation (`VMError::TypeError`), naming the attempted operation and actual operand types (e.g., `cannot add list and int with '+'`, `cannot call value of type int`). |
| `E1020` | Call stack or operand stack overflow (`VMError::CallStackOverflow` / `VMError::StackOverflow`). |
| `E1030` | Value is not iterable in a `for` loop. |
| `E1041` | Field or method not found on model, struct, or map. |
| `E1050` | List or string index out of bounds. |

---

## Legacy & Lint Warnings (`W0001` – `W0099`, `TSW1xxx`, `TSW2xxx`, `TSI3xxx`)

| Code | Meaning |
| :--- | :--- |
| `W0001` | Identifier starts with reserved `__` prefix. |
| `W0010` | Variable shadows an outer-scope binding. |
| `W0011` | Unused variable. |
| `W0015` | Deprecated `fun` keyword (superseded by `TSW1002` / `to`). |
| `TSW1001` | Legacy `make` / `let` / `var` declaration → use `name is value`. |
| `TSW1002` | Legacy `build` / `fun` / `function` → use `to name(params):`. |
| `TSW1003` | Legacy `send` → `return` (canonical). |
| `TSW1004` | Legacy `attempt` → use `try`. |
| `TSW1005` | Legacy `give` → use `return`. |
| `TSW1006` | Legacy `{ }` / `;` delimiters → use `:` + indentation. |
| `TSW1007` | *Retired*: `if` is canonical (`if ...:`); no longer emitted. |
| `TSW1008` | *Retired*: `while` is canonical (`while ...:`); no longer emitted. |
| `TSW1009` | Legacy `import` / `from` → use `use`. |
| `TSW1010` | Legacy `each x in y` → use `for x in y`. |
| `TSW1011` | Legacy `none` → use `null`. |
| `TSW1012` | Legacy `f"..."` → plain `"..."` interpolates `{expr}` directly. |
| `TSW1013` | Legacy `model` → `class`. |
| `TSW1014` | Legacy `std.io.println(x)` → use `say x`. |
| `TSW2001` | Variable declared but never read. |
| `TSW2002` | Variable name shadows an outer scope. |
| `TSI3001` | String concatenation with `+` — consider `"..."` interpolation. |
