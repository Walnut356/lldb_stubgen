import lldb
from typing import Callable, Any


def const(name: str):
    print(f"{getattr(lldb, name).__class__.__name__} {getattr(lldb, name)}", flush=True)

COMMANDS: dict[str, Callable[..., Any]] = {"const": const}


# if __name__ == "__main__":
#     command: str = sys.argv[1]
#     print(sys.version)

#     COMMANDS[command](*sys.argv[2:])
