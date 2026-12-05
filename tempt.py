import ast

with open("temp.py") as f:
    print(ast.dump(ast.parse(f.read())))