// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// O JS minificado não preserva o tipo do receptor: confira também o tipo no TypeScript.
import ts from 'typescript';
import path from 'node:path';

export function findBlobMethods(root) {
  const config = ts.readConfigFile(path.join(root, 'tsconfig.json'), ts.sys.readFile);
  if (config.error) throw new Error('Não foi possível ler tsconfig.json');
  const parsed = ts.parseJsonConfigFileContent(config.config, ts.sys, root);
  const program = ts.createProgram(parsed.fileNames, { ...parsed.options, noEmit: true });
  const checker = program.getTypeChecker();
  const failures = [];
  const src = path.resolve(root, 'src') + path.sep;
  for (const file of program.getSourceFiles()) {
    if (file.isDeclarationFile || !path.resolve(file.fileName).startsWith(src)) continue;
    const visit = node => {
      if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression) && ['arrayBuffer', 'text', 'stream', 'at'].includes(node.expression.name.text)) {
        const receiver = node.expression.expression;
        const symbol = checker.resolveName('Blob', receiver, ts.SymbolFlags.Type, false);
        const type = checker.getTypeAtLocation(receiver);
        const name = node.expression.name.text;
        const blob = name !== 'at' && symbol && !(type.flags & ts.TypeFlags.Any) && checker.isTypeAssignableTo(type, checker.getDeclaredTypeOfSymbol(symbol));
        const at = name === 'at' && (checker.isArrayType(type) || checker.isTupleType(type) || !!(type.flags & ts.TypeFlags.StringLike));
        if (blob || at) {
          const pos = file.getLineAndCharacterOfPosition(node.getStart());
          failures.push(`${path.relative(root, file.fileName)}:${pos.line + 1}: ${blob ? 'Blob.' : 'Array/String.'}${name}`);
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(file);
  }
  return failures;
}
