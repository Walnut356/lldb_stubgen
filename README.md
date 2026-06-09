Reads the LLDB python package's `__init__.py` and generates types stubs for it. Most of the type
information comes from the signatures in the doc comments that are automatically output when LLDB
is compiled. Those are based off of the C++ code's doc comments, and those aren't always accurate
to what the swig bridge wants. They also sometimes don't exist at all, or are in a weird format.
In some of those cases, I've been able to manually go in, confirm the type info, and force
`lldb_stubgen` to generate the right thing. Some of the API's don't seem to quite make sense even
with the correct types (e.g. `SBFile`).

The output `.pyi` is NOT 100% accurate. Take it all with a grain of salt and test within things for
yourself where it makes sense to. LLDB's `script <python code>` command is very useful for this.

At time of writing, there are ~300 errors (from pyrefly) in the output file related to missing type
information for parameters. For the release file, I simply run `pyrefly suppress "lldb.pyi"` to
silence those errors for convenience. Eventually I may get around to fixing all of it, but most of
the commonly used classes for the Rust visualizer scripts should be fairly accurate so it is what it
is. If there's anything incorrect or missing that you'd like fixed, feel free to let me know.

Also, uhh... Don't look too closely at the implementation. It might be the worst code I've ever
written. Communicating back and forth with LLDB via a separate process is somewhat obnoxious, and
so much of the of the stub generation was just handling edge cases as they popped up. `py_sig::sigs`
is just a shorthand macro to initialize a `Vec<RawSig>` from a sorta-python-looking function
signature. I probably spent more time writing the macro by hand than I saved using it, but at least
I managed to avoid a `syn` dependency.
