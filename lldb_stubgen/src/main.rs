#![allow(clippy::zombie_processes)]

use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader, BufWriter, Read, Write},
    process::{ChildStdin, Command, Stdio},
    sync::{
        LazyLock, OnceLock,
        mpsc::{Receiver, TryRecvError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use ruff_python_ast::{
    AtomicNodeIndex, Decorator, Expr, ExprContext, ExprEllipsisLiteral, ExprName,
    ExprNumberLiteral, Int, Number, Parameter, ParameterWithDefault, Stmt, StmtClassDef, StmtExpr,
    StmtFunctionDef, name::Name,
};
use ruff_python_codegen::{Generator, Indentation};
use ruff_python_parser::{Mode, ParseOptions, parse};
use ruff_source_file::LineEnding;

use phf::phf_map;

use py_sig::sigs;

static LLDB_PATH: OnceLock<String> = OnceLock::new();

fn check_constant(
    name: &str,
    child_in: &mut ChildStdin,
    recv: &Receiver<String>,
) -> (String, String) {
    match name {
        "swig_version" => ("tuple[int, int, int]".to_owned(), "...".to_owned()),
        _ => {
            let res = repl(
                format!("script import check;check.const('{name}')").as_str(),
                child_in,
                recv,
            );

            // dbg!(&res);
            // return out;
            res.split_once(" ")
                .map(|x| (x.0.trim().to_owned(), x.1.trim().to_owned()))
                .unwrap_or((res, "...".to_owned()))
        }
    }
}

fn repl(msg: &str, child_in: &mut ChildStdin, recv: &Receiver<String>) -> String {
    child_in.write_all(msg.as_bytes()).unwrap();
    child_in.write_all(b"\n").unwrap();

    child_in.flush().unwrap();

    // let mut ret = 0;

    loop {
        match recv.try_recv() {
            Ok(l) => {
                return l;
                // dbg!(&l);
            }
            // No line received
            Err(TryRecvError::Empty) => {}
            // Handler channel hung up (most likely child process ended)
            Err(TryRecvError::Disconnected) => panic!(),
        }
    }
}

static INDENT: LazyLock<Indentation> = LazyLock::new(|| Indentation::new("    ".to_owned()));

fn unparse_expr(expr: &Expr) -> String {
    let generator = Generator::new(&INDENT, LineEnding::Lf);

    generator.expr(expr)
}

fn unparse_stmt(stmt: &Stmt) -> String {
    let generator = Generator::new(&INDENT, LineEnding::Lf);

    generator.stmt(stmt)
}

fn main() {
    let start = Instant::now();
    let mut init_file_path = String::from_utf8(
        std::process::Command::new("lldb")
            .arg("-P")
            .stdout(Stdio::piped())
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();

    init_file_path = init_file_path.trim().to_owned();

    LLDB_PATH.get_or_init(|| init_file_path.clone());
    init_file_path.push_str("/lldb/__init__.py");

    // println!("{thing}");

    let mut file = File::open(init_file_path).unwrap();
    let mut contents = String::new();

    file.read_to_string(&mut contents).unwrap();

    let module = parse(&contents, ParseOptions::from(Mode::Module)).unwrap();
    let ast = module.into_syntax();
    let stmts = &mut ast.module().unwrap().body;

    let output_file = File::create("lldb.pyi").unwrap();

    let mut output = BufWriter::new(output_file);

    output
        .write_all(b"# ty:ignore[invalid-argument-type, invalid-type-form]\nfrom __future__ import annotations\nfrom typing import Any, Callable, overload, override, TypeAlias, Optional, Literal\nCEnum: TypeAlias = int\n\n")
        .unwrap();

    output.write_all(b"class VoidPtr:\n    def __int__(self): ...\n\n");

    let version = String::from_utf8(
        std::process::Command::new("lldb")
            .arg("--version")
            .stdout(Stdio::piped())
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();

    output
        .write_all(format!("\"\"\"Stubs generated for: {version}\"\"\"\n\n").as_bytes())
        .unwrap();

    let (sender, receiver) = sync_channel::<String>(1024);

    let mut child = Command::new("lldb")
        .env("PYTHONPATH", LLDB_PATH.get().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();

    let mut child_in = child.stdin.take().unwrap();
    let child_out = BufReader::new(child.stdout.unwrap());

    let lldb_thread = thread::spawn(move || {
        let lines = child_out.lines();
        for line in lines {
            if let Ok(l) = line
                && !l.starts_with("(lldb) ")
            {
                sender.send(l).unwrap();
            }
        }
    });

    // println!(
    //     "{}",
    //     repl(
    //         "script import check;check.const('eBasicTypeVoid')",
    //         &mut child_in,
    //         &receiver
    //     )
    // );

    let mut first_class = true;
    let mut class_start = Instant::now();

    for stmt in stmts.iter_mut() {
        match stmt {
            Stmt::Assign(s) => {
                // dbg!(s);
                let n = s
                    .targets
                    .first()
                    .and_then(|x| x.as_name_expr())
                    .unwrap()
                    .id
                    .as_str();

                match n {
                    "debugger_unique_id" => {
                        writeln!(output, "debugger_unique_id: int").unwrap();
                        continue;
                    }
                    "debugger" => {
                        writeln!(output, "debugger: SBDebugger").unwrap();
                        continue;
                    }
                    "target" => {
                        writeln!(output, "target: SBTarget").unwrap();
                        continue;
                    }
                    "process" => {
                        writeln!(output, "process: SBProcess").unwrap();
                        continue;
                    }
                    "thread" => {
                        writeln!(output, "thread: SBThread").unwrap();
                        continue;
                    }
                    "frame" => {
                        writeln!(output, "frame: SBFrame").unwrap();
                        continue;
                    }
                    _ => {}
                }

                let (t, v) = check_constant(n, &mut child_in, &receiver);

                match t.as_str() {
                    "int" => {
                        let num: Int = v
                            .parse::<i64>()
                            .map(|x| (x as u64).into())
                            .unwrap_or_else(|_| v.parse::<u64>().unwrap().into());
                        // Box::new(Expr::NumberLiteral(ExprNumberLiteral {
                        //     value: Number::Int(num),
                        //     node_index: AtomicNodeIndex::default(),
                        //     range: Default::default(),
                        // }))

                        writeln!(output, "{n}: Literal[{num}]");
                    }
                    _ => {
                        writeln!(output, "{n}: {t} = ...").unwrap();
                    }
                };
            }
            Stmt::FunctionDef(f) => {
                // let fn_name = f.name.as_str();
                if is_string_lit(&f.body[0]) {
                    f.body.truncate(1)
                } else {
                    f.body.clear();
                    f.body.push(ellipsis_stmt());
                }
            }
            Stmt::ClassDef(c) => {
                if first_class && c.name.as_str() == "SBAddress" {
                    let elapsed = start.elapsed();
                    println!("finished constants in {elapsed:?}");
                    class_start = Instant::now();
                    first_class = false;
                }
                if c.name.starts_with("_") {
                    continue;
                }

                handle_class(c);
                let text = unparse_stmt(stmt);
                let text = text.replace("\\r\\n", "\n");
                writeln!(output, "{}\n", text).unwrap();
            }
            Stmt::Try(_) | Stmt::Delete(_) | Stmt::Import(_) | Stmt::ImportFrom(_) => continue,
            _ => {
                let text = unparse_stmt(stmt);
                if !text.starts_with("_lldb.") {
                    let text = text.replace("\\r\\n", "\n");
                    writeln!(output, "{}", text).unwrap();
                }
            }
        }
    }

    let class_dur = class_start.elapsed();
    let total = start.elapsed();
    println!("finished classes in {class_dur:?}");
    println!("total time: {total:?}");

    child_in.write_all(b"exit\n").unwrap();
    lldb_thread.join().unwrap();
    // child.wait().unwrap();
}

fn handle_class(class: &mut StmtClassDef) {
    let mut append = Vec::new();

    // LLDB likes to output duplicates of these, so we have to dedupe them.
    let mut eq_seen = false;
    let mut ne_seen = false;
    let mut ipow_seen = false;

    let mut i = 0;
    while i < class.body.len() || !append.is_empty() {
        if !append.is_empty() {
            for f in append.drain(..) {
                class.body.insert(i, Stmt::FunctionDef(f));
                i += 1;
            }
            if i >= class.body.len() {
                break;
            }
        }
        match &mut class.body[i] {
            Stmt::Assign(s) => {
                let n = s
                    .targets
                    .first()
                    .and_then(|x| x.as_name_expr())
                    .unwrap()
                    .id
                    .as_str();

                // println!("{}.{}", class.name.as_str(), n);

                if n == "thisown" || n == "__swig_destroy__" || n == "__repr__" {
                    class.body.remove(i);
                    continue;
                }

                // super lazy, fuck it.
                let expr = unparse_expr(&s.value);
                if expr.starts_with("_lldb.") || n == "re_compile_type" {
                    *s.value = ellipsis_expr();
                }

                i += 1
            }

            Stmt::FunctionDef(f) => {
                let is_eq = f.name.as_str() == "__eq__";
                let is_ne = f.name.as_str() == "__ne__";
                let is_ipow = f.name.as_str() == "__ipow__";
                if eq_seen && is_eq {
                    class.body.remove(i);
                    continue;
                }
                if ne_seen && is_ne {
                    class.body.remove(i);
                    continue;
                }
                if ipow_seen && is_ipow {
                    class.body.remove(i);
                    continue;
                }

                eq_seen = eq_seen || is_eq;
                ne_seen = ne_seen || is_ne;
                ipow_seen = ipow_seen || is_ipow;

                if is_eq || is_ne || matches!(f.name.as_str(), "__repr__" | "__str__") {
                    f.decorator_list.push(override_decorator())
                }

                let is_init = f.name.as_str() == "__init__";

                let f_name = f.name.clone();
                let malformed = class.name.as_str() == "SBEvent" && is_init;

                let doc = f.body[0].clone();

                let docstring = doc
                    .as_expr_stmt()
                    .and_then(|x| x.value.as_string_literal_expr());

                if docstring.is_none() {
                    f.body[0] = ellipsis_stmt();
                    f.body.truncate(1);
                }

                if let Some(mut raw_sig) = resolve_sig(
                    &class.name,
                    &f_name,
                    docstring.map(|x| x.value.to_str()),
                    malformed,
                ) {
                    // if f_name.as_str() == "GetBasicType" && class.name.as_str() == "SBType" {
                    //     println!("here");
                    //     println!("{:?}", &f.parameters)
                    // }

                    // if it's not marked as a static method but we don't have a `self`, insert `self`. Fixes methods with malformed docstrings like SBValue.GetNumChildren
                    if f.decorator_list.is_empty() && raw_sig.is_empty() {
                        let ret = match f_name.as_str() {
                            "GetNumChildren" => Some(Box::new(name_expr("int"))),
                            "MightHaveChildren" => Some(Box::new(name_expr("bool"))),
                            _ => None,
                        };

                        if ret.is_some() {
                            f.returns = ret;
                        }
                    } else if f.decorator_list.is_empty() && raw_sig[0].params.is_empty() {
                        raw_sig[0].params.push(RawParam {
                            name: "self".to_owned(),
                            ty: "".to_owned(),
                            default: None,
                        });
                    }

                    f.body.truncate(1);

                    if !raw_sig.is_empty() {
                        f.parameters.vararg = None;
                        f.parameters.args.clear();
                        f.returns = raw_sig[0].ret.as_ref().map(|x| Box::new(name_expr(x)));

                        for raw in raw_sig[0].params.iter() {
                            if raw.name == "self" || raw.name == "cls" {
                                f.parameters.args.push(ParameterWithDefault {
                                    range: Default::default(),
                                    node_index: Default::default(),
                                    parameter: Parameter {
                                        range: Default::default(),
                                        node_index: Default::default(),
                                        name: ruff_python_ast::Identifier {
                                            id: Name::new(&raw.name),
                                            range: Default::default(),
                                            node_index: Default::default(),
                                        },
                                        annotation: None,
                                    },
                                    default: None,
                                });

                                continue;
                            }

                            f.parameters.args.push(ParameterWithDefault {
                                range: Default::default(),
                                node_index: Default::default(),
                                parameter: Parameter {
                                    range: Default::default(),
                                    node_index: Default::default(),
                                    name: ruff_python_ast::Identifier {
                                        id: Name::new(&raw.name),
                                        range: Default::default(),
                                        node_index: Default::default(),
                                    },
                                    annotation: if !(is_eq || is_ipow || is_ne) {
                                        Some(Box::new(name_expr(&raw.ty)))
                                    } else {
                                        None
                                    },
                                },
                                default: raw.default.as_ref().map(|x| Box::new(name_expr(x))),
                            });
                        }
                    }

                    if raw_sig.len() > 1 {
                        f.decorator_list.push(overload_decorator());

                        for sig in &raw_sig[1..] {
                            let mut overload = StmtFunctionDef {
                                node_index: Default::default(),
                                range: Default::default(),
                                is_async: false,
                                decorator_list: f.decorator_list.clone(),
                                name: f_name.clone(),
                                type_params: None,
                                parameters: f.parameters.clone(),
                                returns: None,
                                body: vec![Stmt::Expr(StmtExpr {
                                    node_index: Default::default(),
                                    range: Default::default(),
                                    value: Box::new(
                                        docstring
                                            .map(|x| Expr::StringLiteral(x.clone()))
                                            .unwrap_or_else(ellipsis_expr),
                                    ),
                                })],
                            };

                            overload.returns = sig.ret.as_ref().map(|x| Box::new(name_expr(x)));

                            overload.parameters.args.clear();
                            for raw in sig.params.iter() {
                                if raw.name == "self" || raw.name == "cls" {
                                    overload.parameters.args.push(ParameterWithDefault {
                                        range: Default::default(),
                                        node_index: Default::default(),
                                        parameter: Parameter {
                                            range: Default::default(),
                                            node_index: Default::default(),
                                            name: ruff_python_ast::Identifier {
                                                id: Name::new(&raw.name),
                                                range: Default::default(),
                                                node_index: Default::default(),
                                            },
                                            annotation: None,
                                        },
                                        default: None,
                                    });

                                    continue;
                                }
                                overload.parameters.args.push(ParameterWithDefault {
                                    range: Default::default(),
                                    node_index: Default::default(),
                                    parameter: Parameter {
                                        range: Default::default(),
                                        node_index: Default::default(),
                                        name: ruff_python_ast::Identifier {
                                            id: Name::new(&raw.name),
                                            range: Default::default(),
                                            node_index: Default::default(),
                                        },
                                        annotation: Some(Box::new(name_expr(&raw.ty))),
                                    },
                                    default: raw.default.as_ref().map(|x| Box::new(name_expr(x))),
                                });
                            }
                            // f.returns = sig.ret.as_ref().map(|x| Box::new(name_expr(x)));

                            append.push(overload)
                        }
                    }
                } else {
                    f.body[0] = ellipsis_stmt();
                    f.body.truncate(1);
                }
                i += 1;
            }
            Stmt::ClassDef(c) => {
                handle_class(c);
                i += 1;
            }
            _ => i += 1,
        }
    }
}

fn ellipsis_expr() -> Expr {
    Expr::EllipsisLiteral(ExprEllipsisLiteral {
        ..Default::default()
    })
}

fn ellipsis_stmt() -> Stmt {
    Stmt::Expr(StmtExpr {
        value: Box::new(ellipsis_expr()),
        node_index: Default::default(),
        range: Default::default(),
    })
}

fn name_expr(name: &str) -> Expr {
    Expr::Name(ExprName {
        node_index: Default::default(),
        range: Default::default(),
        id: Name::new(name),
        ctx: ExprContext::Load,
    })
}

fn overload_decorator() -> Decorator {
    Decorator {
        range: Default::default(),
        node_index: Default::default(),
        expression: Expr::Name(ExprName {
            node_index: Default::default(),
            range: Default::default(),
            id: Name::new("overload"),
            ctx: ExprContext::Load,
        }),
    }
}

fn override_decorator() -> Decorator {
    Decorator {
        range: Default::default(),
        node_index: Default::default(),
        expression: Expr::Name(ExprName {
            node_index: Default::default(),
            range: Default::default(),
            id: Name::new("override"),
            ctx: ExprContext::Load,
        }),
    }
}

fn is_string_lit(stmt: &Stmt) -> bool {
    stmt.as_expr_stmt()
        .is_some_and(|x| x.value.as_string_literal_expr().is_some())
}

#[derive(Default, Clone)]
struct RawParam {
    name: String,
    ty: String,
    default: Option<String>,
}

impl RawParam {
    pub fn new(name: &'static str, ty: &'static str, default: Option<&'static str>) -> Self {
        Self {
            name: name.to_string(),
            ty: ty.to_string(),
            default: default.map(|x| x.to_string()),
        }
    }

    pub fn _self() -> Self {
        Self {
            name: "self".to_owned(),
            ty: "".to_owned(),
            default: None,
        }
    }
}

#[derive(Default)]
struct RawSig {
    params: Vec<RawParam>,
    ret: Option<String>,
}

impl RawSig {
    pub fn new(params: &[RawParam], ret: Option<&'static str>) -> Self {
        Self {
            params: params.to_vec(),
            ret: ret.map(|x| x.to_string()),
        }
    }

    pub fn empty() -> Self {
        Self {
            params: vec![],
            ret: None,
        }
    }

    pub fn getter(ret: &'static str) -> Self {
        Self {
            params: vec![RawParam::_self()],
            ret: Some(ret.to_owned()),
        }
    }
}

// macro_rules! param_builder {
//     ($param:literal: $ty:literal) => {
//         RawParam {
//             name: $param.to_owned(),
//             ty: $ty.to_owned(),
//             default: None,
//         }
//     };
//     ($param:literal: $ty:literal, $($tail:tt)*) => {
//             param_builder!($param: $ty)
//             // param_builder!($($tail)*),

//         // RawParam {
//         //     name: $param.to_owned(),
//         //     ty: $ty.to_owned(),
//         //     default: None,
//         // }
//         // $(param_builder!($tail))*

//     };
//     // ($param:literal: $ty:literal = $default:literal$(,)?) => {
//     //     RawParam {
//     //         name: $param.to_owned(),
//     //         ty: $ty.to_owned(),
//     //         default: Some($default.to_owned()),
//     //     }
//     // };
//     (-> $x:tt) => {
//     }
// }

// macro_rules! sig {
//     ($($param:literal: $ty:tt),* $(,)?-> $ret:literal) => {
//         RawSig {
//             params: vec![
//                 $(param_builder!{$param: $ty}),*
//             ],
//             ret: Some($ret.to_owned())
//         }
//     };
//     ($($param:literal: $($ty:tt)*),*) => {
//         RawSig {
//             params: vec![
//                 $(param_builder!{$param: $($ty)*}),*
//             ],
//             ret: None
//         }
//     };
// }

// macro_rules! ret_maybe {
//     () => {None};
//     ($token: tt $($tail:tt)*) => {
//         ret_maybe!($($tail)*)
//     };
//     (-> $ret:literal) => {
//         Some($ret.to_owned())
//     };
// }

// /// Same as `sig!()`, but inserts a `self` param
// macro_rules! method {
//     ($param:literal: $($ty:tt)*) => {
//         RawSig {
//             params:vec![
//                 param_builder!{"self": "", $param: $($ty)*},
//             ],
//             ret: ret_maybe!($($ty)*)
//         }
//     };
//     (-> $ret:literal) => {
//         RawSig {
//             params: vec![
//                 RawParam {
//                     name: "self".into(),
//                     ty: "".into(),
//                     default: None,
//                 },
//             ],
//             ret: Some($ret.to_owned())
//         }
//     };
//     () => {
//                 RawSig {
//             params: vec![
//                 RawParam {
//                     name: "self".into(),
//                     ty: "".into(),
//                     default: None,
//                 },
//             ],
//             ret: None
//         }
//     }
//     // ($($param:literal: $ty:tt),* -> $ret:literal) => {
//     //     RawSig {
//     //         params: vec![
//     //             RawParam {
//     //                 name: "self".into(),
//     //                 ty: "".into(),
//     //                 default: None,
//     //             },
//     //             $(param_builder!{$param: $ty}),*
//     //         ],
//     //         ret: Some($ret.to_owned())
//     //     }
//     // };

// }

fn resolve_sig(
    class_name: &str,
    fn_name: &str,
    docstring: Option<&str>,
    malformed: bool,
) -> Option<Vec<RawSig>> {
    sig_override(class_name, fn_name)
        .or_else(|| docstring.map(|d| sig_from_docstring(fn_name, d, malformed)))
}

fn sig_from_docstring(fn_name: &str, docstring: &str, malformed: bool) -> Vec<RawSig> {
    let is_init = fn_name == "__init__";

    let mut res = Vec::new();

    let lines: &mut dyn Iterator<Item = &str> = if !malformed {
        &mut docstring.lines().filter_map(|x| {
            let x = x.trim();
            if x.starts_with(fn_name) && (x.ends_with(")") || x.contains("-> ")) {
                x.strip_prefix(fn_name)
            } else {
                None
            }
        })
    } else {
        &mut docstring
            .split(" (make an event that contains a C string)")
            .filter_map(|x| x.strip_prefix(fn_name))
    };

    for line in lines.into_iter() {
        let mut sig = RawSig::default();

        let (params, ret_info) = line
            .split_once(") -> ")
            .unwrap_or_else(|| line.split_once(')').unwrap());

        if !ret_info.is_empty() && !is_init {
            sig.ret = Some(
                c_type_to_py(
                    ret_info
                        .trim()
                        .strip_suffix(" (make an event that contains a C string)")
                        .unwrap_or(ret_info),
                )
                .to_owned(),
            );
        }

        let p = params.strip_prefix('(').unwrap_or_else(|| {
            dbg!(line);
            dbg!(params);
            todo!()
        });

        if !p.is_empty() {
            sig.params = p
                .split(',')
                .map(|x| {
                    x.rsplit_once(" ").unwrap_or_else(|| match x {
                        "self" => ("", "self"),
                        "buffer" => ("list[int]", "buffer"),
                        _ => {
                            dbg!(line);
                            dbg!(params);
                            dbg!(p);
                            todo!()
                        }
                    })
                })
                .map(|x| {
                    let mut name = x.1.trim();
                    let mut default = None;
                    if name.contains("=") {
                        (name, default) = name
                            .split_once("=")
                            .map(|x| (x.0, Some(x.1.to_owned())))
                            .unwrap();

                        if let Some(d) = default.as_mut() {
                            if d.ends_with("U") {
                                d.pop();
                            } else if d.ends_with("ULL") {
                                d.truncate(d.len() - 3);
                            }
                        }
                    } else {
                        name = name.split_once("=").map(|x| x.0).unwrap_or(name);
                    }

                    let mut ty = c_type_to_py(x.0.trim());

                    if ty == "str" && default.as_ref().is_some_and(|x| x == "None") {
                        ty.clear();
                        ty.push_str("Optional[str]");
                    }

                    RawParam {
                        name: name.to_owned(),
                        ty,
                        default,
                    }
                })
                .collect();
        }

        res.push(sig);
    }

    res
}

fn sig_override(class_name: &str, func_name: &str) -> Option<Vec<RawSig>> {
    OVERRIDES_BY_CLASS
        .get(class_name)
        .and_then(|x| x.get(func_name))
        .map(|x| x())
}

static OVERRIDES_BY_CLASS: phf::Map<&'static str, &phf::Map<&'static str, fn() -> Vec<RawSig>>> = phf_map!(
    "SBDebugger" => &SB_DEBUGGER_OVERRIDES,
    "SBFile" => &SB_FILE_OVERRIDES,
    "SBAttachInfo" => &SB_ATTACH_INFO_OVERRIDES,
    "SBBlock" => &SB_BLOCK_OVERRIDES,
    "SBBreakpoint" => &SB_BREAKPOINT_OVERRIDES,
    "SBProcess" => &SB_PROCESS_OVERRIDES,
    "SBCommandInterpreter" => &SB_COMMAND_INTERPRETER_OVERRIDES,
    "SBData" => &SB_DATA_OVERRIDES,
    "ranges_access" => &RANGES_ACCESS_OVERRIDES,
    "SBValue" => &SB_VALUE_OVERRIDES,
    "SBTarget" => &SB_TARGET_OVERRIDES,
);

static SB_TARGET_OVERRIDES: phf::Map<&'static str, fn() -> Vec<RawSig>> = phf_map!(
   "LaunchSimple" => || sigs![("self", "argv": "Optional[list[str]]", "envp": "Optional[list[str]]", "working_directory": "Optional[str]")]
);

static SB_PROCESS_OVERRIDES: phf::Map<&'static str, fn() -> Vec<RawSig>> = phf_map!(
   "ReadMemory" => || sigs![("self", "addr": "int", "length": "int", "error": "SBError") -> "bytes"]
);

static SB_BLOCK_OVERRIDES: phf::Map<&'static str, fn() -> Vec<RawSig>> = phf_map!(
    "get_range_at_index" => || sigs![
            ("self", "idx": "int") -> "list[SBAddress]"
        ],
);

static SB_DEBUGGER_OVERRIDES: phf::Map<&'static str, fn() -> Vec<RawSig>> = phf_map!(
    "GetBroadcasterClass" => || sigs!(-> CEnum),
    "SupportsLanguage" => || sigs![("language": "CEnum") -> "bool"],
    "GetProgressFromEvent" => || sigs![("event": "SBEvent") -> "list[Any]"],
    "GetProgressDataFromEvent"
    | "GetDiagnosticFromEvent" => || sigs![("event": "SBEvent") -> "SBStructuredData"],
    "InitializeWithErrorHandling" => || sigs!(-> "SBError"),
    "Create" => || sigs![
        -> "SBDebugger",
        ("source_init_files": "bool", "log_output_callback": "Optional[Callable[..., Any]]") -> "SBDebugger",
    ],
    "Destroy" => || sigs![("debugger": "SBDebugger")]
    ,
    "GetSetting" => || sigs![("self", "setting": "Optional[str]" = "None")],
    "SetAsync" => || sigs![("self", "b": "bool")],
    "SkipLLDBInitFiles"
        | "SkipAppInitFiles" => || sigs![("self", "b": "bool")],
    "GetAsync" => || sigs![("self") -> "bool"],
    "SetInputString" => || sigs![("self", "data": "str") -> "SBError"],
    "SetInputFile"
        | "SetOutputFile"
        | "SetErrorFile" => || sigs![("self", "file": "str | SBFile") -> "SBError"],
    "GetInputFile"
        | "GetOutputFile"
        | "GetErrorFile" => || sigs![("self") -> "SBFile"],
    "GetCommandInterpreter" => || sigs![("self") -> "SBCommandInterpreter"],
    "HandleCommand" => || sigs![("self", "command": "str")],
    "GetListener" => || sigs![("self") -> "SBListener"],
    "HandleProcessEvent" => || sigs![
        ("self", "process": "SBProcess", "event": "SBEvent", "f1": "SBFile", "f2": "SBFile")
    ],
    "CreateTargetWithFileAndTargetTriple" => || sigs![("self", "filename": "str", "target_triple": "str") -> "SBTarget"],
    "CreateTargetWithFileAndArch" | "FindTargetWithFileAndArch" => || sigs![("self", "filename": "str", "archname": "str") -> "SBTarget"],
    "CreateTarget" => || sigs![
        ("self", "filename": "str") -> "SBTarget",
        ("self", "filename": "str", "target_triple": "str", "archname": "str", "add_dependent_modules": "bool") -> "SBTarget"
    ],
    "GetTargetAtIndex" => || sigs![("self", "idx": "int") -> "SBTarget"],
    "GetIndexOfTarget" => || sigs![("self", "target": "SBTarget") -> "int"],
    "FindTargetWithProcessID" => || sigs![("self", "pid": "int") -> "SBTarget"],
    "FindTargetByGloballyUniqueID" => || sigs![("self", "id": "int") -> "SBTarget"],
    "GetSelectedTarget" => || sigs![("self") -> "SBTarget"],
    "SetSelectedTarget" => || sigs![("self", "target": "SBTarget")],
    "GetSelectedPlatform" => || sigs![("self") -> "SBPlatform"],
    "SetSelectedPlatform" => || sigs![("self", "platform": "SBPlatform")],
    "GetSourceManager" => || sigs![("self") -> "SBSourceManager"],
    "SetCurrentPlatform" => || sigs![("self", "platform_name": "str")],
    "SetCurrentPlatformSDKRoot" => || sigs![("self", "sysroot": "str")],
    "SetUseExternalEditor"
        | "SetUseColor"
        | "SetShowInlineDiagnostics"
        | "SetUseSourceCache"
        | "SetCloseInputOnEOF" => || sigs![("self", "input": "bool")],
    "GetUseExternalEditor"
        | "GetUseColor"
        | "GetUseSourceCache"
        | "GetCloseInputOnEOF" => || sigs![("self") -> "bool"],
    "GetDefaultArchitecture" => || sigs![("arch_name": "str", "arch_name_len": "int") -> "bool"],
    "SetDefaultArchitecture" => || sigs![("arch_name": "str") -> "bool"],
    "GetScriptingLanguage" => || sigs![("self", "script_language_name": "str")-> "CEnum"],
    "GetScriptInterpreterInfo" => || sigs![("self", "language": "CEnum") -> "SBStructuredData"],
    "GetVersionString" => || sigs![() -> "str"],
    "StateAsCString" => || sigs![("state": "CEnum") -> "str"],
    "GetBuildConfiguration" => || sigs![() -> "SBStructuredData"],
    "StateIsRunningState" | "StateIsStoppedState" => || sigs![("state": "CEnum") -> "bool"],
    "EnableLog" => || sigs![("self", "channel": "str", "categories": "list[str]") -> "bool"],
    "SetLoggingCallback" | "SetDestroyCallback" => || sigs![("self", "callback": "Optional[Callable[..., Any]]")],
    "AddDestroyCallback" => || sigs![("self", "destroy_callback": "Optional[Callable[..., Any]]") -> "CEnum"],
    "RemoveDestroyCallback" => || sigs![("self", "token": "CEnum") -> "bool"],
    "DispatchInput"=> || sigs![("self", "data": "str")],
    "GetInstanceName"
        | "GetPrompt"
        | "GetReproducerPath" => || sigs![("self") -> "str"],
    "FindDebuggerWithID" => || sigs![("id": "int") -> "SBDebugger"],
    "SetInternalVariable" => || sigs![("var_name": "str", "value": "str", "debugger_instance_name": "str") -> "SBError"],
    "GetInternalVariableValue" => || sigs![("var_name": "str", "debugger_instance_name": "str") -> "SBStringList"],
    "GetDescription" => || sigs![("self", "description": "SBStream") -> "bool"],
    "SetTerminalWidth" | "SetTerminalHeight" => || sigs![("self", "val": "int")],
    "GetTerminalHeight"
        | "GetTerminalWidth"
        | "GetID"
        | "GetNumTargets"
        | "GetScriptLanguage"
        | "GetREPLLanguage"
        | "GetNumCategories" => || sigs![("self") -> "int"],
    "SetPrompt" => || sigs![("self", "prompt": "str")],
    "SetScriptLanguage" | "SetREPLLanguage"=> || sigs![("self", "lang": "CEnum")],
    "GetCategory" => || sigs![
        ("self", "name": "str") -> "SBTypeCategory",
        ("self", "lang": "CEnum") -> "SBTypeCategory",
    ],
    "CreateCategory"=> || sigs![("self", "category_name": "str") -> "SBTypeCategory"],
    "DeleteCategory"=> || sigs![("self", "category_name": "str") -> "bool"],
    "GetCategoryAtIndex"=> || sigs![("self", "index": "int") -> "SBTypeCategory"],
    "GetDefaultCategory"=> || sigs![("self") -> "SBTypeCategory"],
    "GetFormatForType" => || sigs![("self", "type_name_spec": "SBTypeNameSpecifier") -> "SBTypeFormat"],
    "GetSummaryForType" => || sigs![("self", "type_name_spec": "SBTypeNameSpecifier") -> "SBTypeSummary"],
    "GetFilterForType" => || sigs![("self", "type_name_spec": "SBTypeNameSpecifier") -> "SBTypeFilter"],
    "GetSyntheticForType" => || sigs![("self", "type_name_spec": "SBTypeNameSpecifier") -> "SBTypeSynthetic"],
    "RunREPL" => || sigs![("self", "language": "CEnum", "repl_options": "str") -> "SBError"],
    "LoadTraceFromFile" => || sigs![("self", "error": "SBError", "trace_description_file": "SBFileSpec") -> "SBTrace"],
    "SetOutputFileHandle"
        | "SetInputFileHandle"
        | "SetErrorFileHandle" => || sigs![("self", "file": "Any", "transfer_ownership": "Any")]

);

static SB_FILE_OVERRIDES: phf::Map<&'static str, fn() -> Vec<RawSig>> = phf_map!(
    "Read" | "Write" => || sigs![("self", "buffer": "bytearray") -> "tuple[SBError, int]"],
);

static SB_ATTACH_INFO_OVERRIDES: phf::Map<&'static str, fn() -> Vec<RawSig>> = phf_map!(
    "SetWaitForLaunch" => || sigs![
        ("self", "wait_for_next_process": "bool", "async_attach": "bool"="False"),
    ],
    "SetListener" | "SetShadowListener" => || sigs![
        ("self", "listener": "SBListener")
    ]
);

static RANGES_ACCESS_OVERRIDES: phf::Map<&'static str, fn() -> Vec<RawSig>> = phf_map!(
    "__init__" => || sigs![("self", "sbblock": "SBBlock")],
    "__getitem__" => || sigs![("self", "key": "int | SBBlock") -> "list[SBAddress]"]
);

static SB_BREAKPOINT_OVERRIDES: phf::Map<&'static str, fn() -> Vec<RawSig>> = phf_map!(
    "SetIsHardware" => || sigs![("self", "is_hardware": "bool")],
    "AddLocation" => || sigs![("self", "address": "SBAddress") -> "SBError"]
);

static SB_COMMAND_INTERPRETER_OVERRIDES: phf::Map<&'static str, fn() -> Vec<RawSig>> = phf_map!(
    "CommandExists"
    | "UserCommandExists"
    | "AliasExists" => || sigs![("self", "cmd": "str") -> "bool"],
    "GetIOHandlerControlSequence" => || sigs![("self", "character": "str") -> "str"],
    "AllowExitCodeOnQuit" | "SetAllowRepeats" => || sigs![("self", "allow": "bool")],
    "ResolveCommand" => || sigs![("self", "command_line": "str", "result": "SBCommandReturnObject")],
);

static SB_DATA_OVERRIDES: phf::Map<&'static str, fn() -> Vec<RawSig>> = phf_map!(
    "CreateDataFromInt" => || sigs![("cls", "value": "int", "size": "Optional[int]"="None", "target": "Optional[SBTarget]"="None", "ptr_size": "Optional[int]"="None", "endian": "Optional[CEnum]"="None") -> "SBData"],
    "_make_helper" => || sigs![("self", "sbdata": "SBData", "getfunc": "Callable[[SBData, SBError, slice | int], list[int] | list[float]]", "itemsize": "int") -> "read_data_helper"],
    "ReadRawData" => || sigs![("self", "error": "SBError", "offset": "int", "length": "int") -> "bytes"]
);

static SB_VALUE_OVERRIDES: phf::Map<&'static str, fn() -> Vec<RawSig>> = phf_map!(
    "GetOpaqueType" => || sigs![("self") -> "Optional[VoidPtr]"],
    "GetNumChildren" => || sigs![("self") -> "int", ("self", "max": "int") -> "int"],
    "synthetic_child_from_expression" => || sigs![("self", "name": "str", "expr": "str", "options": "Optional[SBExpressionOptions]" = "None") -> "SBValue"],
    "synthetic_child_from_data" => || sigs![("self", "name": "str", "data": "SBData", "type": "SBType") -> "SBValue"],
    "synthetic_child_from_address" => || sigs![("self", "name": "str", "addr": "int", "type": "SBType") -> "SBValue"],
    "Clone" => || sigs![("self", "new_name": "str") -> "SBValue"]
);

fn c_type_to_py(ty: &str) -> String {
    static MAP: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
        HashMap::from([
            ("SBError, bytes_read", "tuple[SBError, int]"),
            ("SBError, written_read", "tuple[SBError, int]"),
            ("std::string", "str"),
            ("string", "str"),
            ("char const *", "str"),
            ("char const", "str"),
            ("char *", "str"),
            ("uint32_t", "int"),
            ("uint16_t", "int"),
            ("int16_t", "int"),
            ("int8_t", "int"),
            ("lldb::addr_t", "int"),
            ("lldb::pid_t", "int"),
            ("lldb::break_id_t", "int"),
            ("lldb::tid_t", "int"),
            ("size_t", "int"),
            ("lldb::offset_t", "int"),
            ("int &", "int"),
            ("int64_t", "int"),
            ("uint64_t", "int"),
            ("lldb::thread_func_t", "int"),
            ("lldb::thread_t", "int"),
            ("lldb::pid_t const", "int"),
            ("uint32_t const", "int"),
            ("lldb::watch_id_t", "int"),
            ("lldb::user_id_t", "int"),
            ("uint8_t", "int"),
            ("int32_t", "int"),
            ("lldb::queue_id_t", "int"),
            ("bool &", "bool"),
            ("char const **", "list[str]"),
            ("lldb::ScriptObjectPtr const", "SBScriptObject"),
            ("void *", "list[int]"),
            ("void const *", "list[int]"),
            ("uint64_t *", "list[int]"),
            ("int64_t *", "list[int]"),
            ("int32_t *", "list[int]"),
            ("uint32_t *", "list[int]"),
            ("uint8_t const *", "list[int]"),
            ("double *", "list[float]"),
            ("float *", "list[float]"),
            ("double", "float"),
            ("long double", "float"),
            ("lldb::SBCommunication::ReadThreadBytesReceived", "Any"),
            ("lldb::thread_result_t *", "Any"),
            ("lldb::CommandArgumentType const", "Any"),
            ("lldb::CommandArgumentType", "Any"),
            ("lldb::ScriptObjectPtr", "Any"),
            ("lldb::DynamicValueType", "CEnum"),
            ("lldb::DescriptionLevel", "CEnum"),
            ("lldb::ReturnStatus", "CEnum"),
            ("lldb::CommandOverrideCallback", "CEnum"),
            ("lldb::SBCommandPrintCallback", "CEnum"),
            ("lldb::FileSP", "CEnum"),
            ("lldb::SaveCoreStyle", "CEnum"),
            ("lldb::ByteOrder", "CEnum"),
            ("lldb::ErrorType", "CEnum"),
            ("lldb::LanguageType", "CEnum"),
            ("lldb::SBSourceLanguageName", "CEnum"),
            ("lldb::ValueType", "CEnum"),
            ("lldb::PathType", "CEnum"),
            ("lldb::BasicType", "CEnum"),
            ("lldb::RunDirection", "CEnum"),
            ("lldb::InstrumentationRuntimeType", "CEnum"),
            ("lldb::SymbolType", "CEnum"),
            ("lldb::AddressMaskType", "CEnum"),
            ("lldb::ScriptLanguage", "CEnum"),
            ("lldb::AddressMaskRange", "CEnum"),
            ("lldb::QueueItemKind", "CEnum"),
            ("lldb::MatchType", "CEnum"),
            ("lldb::RunMode", "CEnum"),
            ("lldb::FormatterMatchType", "CEnum"),
            ("lldb::TypeSummaryCapping", "CEnum"),
            ("lldb::Format", "CEnum"),
            ("lldb::WatchpointWriteType", "CEnum"),
            ("lldb::ConnectionStatus &", "CEnum"),
            ("lldb::BreakpointEventType", "CEnum"),
            ("lldb::ConnectionStatus", "CEnum"),
            ("lldb::InstructionControlFlowKind", "CEnum"),
            ("lldb::StateType", "CEnum"),
            ("lldb::TemplateArgumentKind", "CEnum"),
            ("lldb::WatchpointEventType", "CEnum"),
            ("lldb::QueueKind", "CEnum"),
            ("lldb::SectionType", "CEnum"),
            ("lldb::StopReason", "CEnum"),
            ("lldb::MemberFunctionKind", "CEnum"),
            ("TypeClass", "CEnum"),
            ("lldb::WatchpointValueKind", "CEnum"),
        ])
    });
    MAP.get(ty).unwrap_or(&ty).to_string()
}

/// Malformed, requires extra processing
const SBEVENT_INIT: &str = "__init__(self, int type, str data) -> SBEvent (make an event that contains a C string)__init__(self, int type, str data) -> SBEvent (make an event that contains a C string)__init__(self, int type, str data) -> SBEvent (make an event that contains a C string)";
