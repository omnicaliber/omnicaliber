import { mkdir, mkdtemp, realpath, rm, writeFile } from 'node:fs/promises';
import { isBuiltin } from 'node:module';
import { tmpdir } from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { createInterface } from 'node:readline';
import { cruise } from 'dependency-cruiser';
import ts from 'typescript';

function imports(sourceFile, issue) {
  const found = [];
  function visit(node) {
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) {
      const specifier = node.moduleSpecifier;
      if (specifier && ts.isStringLiteral(specifier)) {
        const bindings = node.importClause?.namedBindings ?? node.exportClause;
        const onlyTypes =
          node.importClause?.isTypeOnly ||
          node.isTypeOnly ||
          (bindings?.elements?.length > 0 &&
            bindings.elements.every((element) => element.isTypeOnly) &&
            !node.importClause?.name);
        found.push({
          module: specifier.text,
          node,
          kind: onlyTypes ? 'type-only' : 'runtime',
        });
      }
    } else if (ts.isImportEqualsDeclaration(node)) {
      const specifier = node.moduleReference.expression;
      if (specifier && ts.isStringLiteral(specifier)) {
        found.push({
          module: specifier.text,
          node,
          kind: node.isTypeOnly ? 'type-only' : 'runtime',
        });
      }
    } else if (ts.isCallExpression(node)) {
      const name = node.expression.getText(sourceFile);
      if (name === 'import' || name === 'require') {
        if (
          node.arguments.length === 1 &&
          ts.isStringLiteral(node.arguments[0])
        ) {
          found.push({ module: node.arguments[0].text, node, kind: 'runtime' });
        } else {
          issue('computed import/require cannot be resolved');
        }
      } else if (
        ['eval', 'Function', 'createRequire', 'process.dlopen'].includes(
          name,
        ) ||
        name.endsWith('.createRequire')
      ) {
        issue('dynamic code or loader requires runtime connection analysis');
      }
    } else if (ts.isImportTypeNode(node)) {
      const literal = node.argument.literal;
      if (literal && ts.isStringLiteral(literal)) {
        found.push({ module: literal.text, node, kind: 'type-only' });
      }
    }
    ts.forEachChild(node, visit);
  }
  visit(sourceFile);
  return found;
}

export async function extract(request) {
  const temporary = await mkdtemp(
    path.join(tmpdir(), 'omnicaliber-depcruise-'),
  );
  const directory = await realpath(temporary);
  const previous = process.cwd();
  const nodes = new Map();
  const parsed = new Map();
  const outcomes = [];
  const edges = [];
  const issue = (target, reason) => {
    outcomes.push({ target, status: 'inconclusive', reason });
  };
  const terminals = new Set(request.terminals);
  try {
    for (const [file, capture] of Object.entries(request.files)) {
      const destination = path.join(directory, file);
      if (!destination.startsWith(directory + path.sep)) {
        throw new Error('invalid capture path');
      }
      await mkdir(path.dirname(destination), { recursive: true });
      let source = capture.source;
      if (/\.(?:[cm]?[jt]sx?)$/.test(file)) {
        nodes.set(file, { id: file, file, kind: 'module' });
        const tree = ts.createSourceFile(
          file,
          source,
          ts.ScriptTarget.Latest,
          true,
        );
        if (tree.parseDiagnostics.length > 0) {
          issue(
            file,
            `TypeScript parser ${ts.version}: ${tree.parseDiagnostics.map((d) => ts.flattenDiagnosticMessageText(d.messageText, ' ')).join('; ')}`,
          );
          source = '';
          parsed.set(file, []);
        } else {
          parsed.set(
            file,
            imports(tree, (reason) => issue(file, reason)).map((item) => ({
              ...item,
              span: {
                start: Buffer.byteLength(
                  source.slice(0, item.node.getStart(tree)),
                ),
                end: Buffer.byteLength(source.slice(0, item.node.end)),
              },
            })),
          );
        }
      } else if (file.endsWith('.json')) {
        const config = JSON.parse(source);
        if (config.extends || config.references) {
          throw new Error(
            'external tsconfig inheritance/references are unsupported',
          );
        }
      } else {
        throw new Error(`unsupported capture extension: ${file}`);
      }
      await writeFile(destination, source);
    }
    if (parsed.size === 0) {
      throw new Error('no code files in dependency inventory');
    }
    process.chdir(directory);
    const tsconfig = request.options.tsconfig;
    if (tsconfig && !Object.hasOwn(request.files, tsconfig)) {
      throw new Error('tsconfig must be captured');
    }
    const { output } = await cruise(parsed.keys().toArray(), {
      baseDir: directory,
      outputType: 'json',
      tsPreCompilationDeps: true,
      ...(tsconfig && { tsConfig: { fileName: tsconfig } }),
      enhancedResolveOptions: {
        exportsFields: ['exports'],
        conditionNames: ['import', 'require', 'node', 'default'],
      },
    });
    const graph = typeof output === 'string' ? JSON.parse(output) : output;
    const parser = graph.summary.environment?.transpilersFound?.find(
      (entry) => entry.name === 'typescript',
    );
    if (!parser?.available) {
      throw new Error('dependency-cruiser TypeScript parser unavailable');
    }
    const modules = new Map(
      graph.modules.map((module) => [module.source, module]),
    );
    for (const [file, statements] of parsed) {
      const module = modules.get(file);
      if (!module) {
        issue(file, 'dependency-cruiser omitted captured module');
        continue;
      }
      const accounted = new Set();
      for (const statement of statements) {
        const dependencies = module.dependencies.filter(
          (dependency) =>
            dependency.module === statement.module ||
            (isBuiltin(statement.module) &&
              dependency.module === statement.module.replace(/^node:/u, '')),
        );
        if (dependencies.length === 0) {
          issue(file, `unrepresented import: ${statement.module}`);
          continue;
        }
        for (const dependency of dependencies) {
          accounted.add(dependency.module);
          const resolved = path.isAbsolute(dependency.resolved)
            ? path.relative(directory, dependency.resolved)
            : path.normalize(dependency.resolved);
          let target = statement.module;
          if (nodes.has(resolved)) {
            target = resolved;
          } else if (statement.module.startsWith('.')) {
            target = path.posix.normalize(
              path.posix.join(path.posix.dirname(file), statement.module),
            );
          }
          if (!nodes.has(target)) {
            let kind = 'unresolved';
            if (isBuiltin(target)) {
              kind = 'stdlib';
            } else if (terminals.has(target)) {
              kind = 'terminal';
            }
            nodes.set(target, { id: target, kind });
          }
          edges.push({
            source: file,
            target,
            file,
            span: statement.span,
            kind: statement.kind,
          });
        }
      }
      for (const dependency of module.dependencies) {
        if (!accounted.has(dependency.module)) {
          issue(file, `dependency lacks source evidence: ${dependency.module}`);
        }
      }
    }
    return {
      request_identity: request.request_identity,
      producer: `dependency-cruiser/${graph.summary.environment.version};typescript/${ts.version};node/${process.version}`,
      scanned: Object.keys(request.files).toSorted((a, b) =>
        a.localeCompare(b),
      ),
      nodes: nodes.values().toArray(),
      imports: edges,
      outcomes,
    };
  } finally {
    process.chdir(previous);
    await rm(directory, { recursive: true, force: true });
  }
}

if (
  process.argv[1] &&
  import.meta.url === new URL(`file://${process.argv[1]}`).href
) {
  const reader = createInterface({ input: process.stdin });
  for await (const line of reader) {
    const request = JSON.parse(line);
    let response;
    try {
      if (request.operation !== 'extract-dependencies@1') {
        throw new Error('unsupported dependency operation');
      }
      response = { result: await extract(request) };
    } catch (error) {
      response = { error: String(error) };
    }
    process.stdout.write(
      `${JSON.stringify({ protocol: 2, request: request.request, export: request.export, id: 'dependency-cruiser', version: '1.0.0', ...response })}\n`,
    );
  }
}
