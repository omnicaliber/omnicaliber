import {
  type CollectedFact,
  fileSetRule,
  Incomplete,
  Worker,
} from '../src/worker.ts';

function operation({ value }: CollectedFact): [string, string] {
  if (
    !isMapping(value) ||
    typeof value.method !== 'string' ||
    typeof value.path !== 'string'
  ) {
    throw new TypeError('Expected a method and path');
  }
  return [value.method, value.path];
}

const operations = fileSetRule({
  options: () => ({}),
  *collect(member, _options, declareDependencies) {
    declareDependencies({});
    let number = 0;
    for (const match of member.source.matchAll(/([^\r\n]*)(?:\r\n?|\n|$)/gu)) {
      number++;
      const line = match[1];
      if (!line.startsWith('route ')) {
        continue;
      }
      const route = /^(route +)([A-Z]+) +(\/[^\p{White_Space}\p{Cc}]*)$/u.exec(
        line,
      );
      if (!route) {
        yield new Incomplete(`Malformed route at line ${number}`);
        continue;
      }
      yield member.sourceFact(
        match.index + route[1].length,
        match.index + line.length,
        { method: route[2], path: route[3] },
      );
    }
  },
});

const routes = fileSetRule({
  options: () => ({}),
  *compare(sets, _options, declareDependencies) {
    declareDependencies({});
    for (const [source, target] of [
      ['server', 'specs'],
      ['specs', 'server'],
    ]) {
      const registered = new Set<string>();
      const byPath = new Map<string, CollectedFact>();
      const targets = sets[target].facts;
      for (const fact of targets) {
        const [method, path] = operation(fact);
        registered.add(`${method} ${path}`);
        if (!byPath.has(path)) {
          byPath.set(path, fact);
        }
      }
      const sources = sets[source].facts;
      for (const fact of sources) {
        const [method, path] = operation(fact);
        const key = `${method} ${path}`;
        if (registered.has(key)) {
          continue;
        }
        const other = byPath.get(path);
        yield fact.finding(`${key} missing from ${target}`, {
          related: other ? [other] : [],
          requiresComplete: [target],
        });
      }
    }
  },
});

function isMapping(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

const hookScripts = fileSetRule({
  options: () => ({}),
  *collect(member, _options, declareDependencies) {
    declareDependencies({});
    let data = member.data;
    if (member.set === 'hooks') {
      for (const key of ['jobs', 'docs', 'hooks']) {
        data = isMapping(data) ? data[key] : undefined;
      }
      if (!Array.isArray(data)) {
        yield new Incomplete('Expected a list at /jobs/docs/hooks');
        return;
      }
      for (const [index, name] of data.entries()) {
        const pointer = `/jobs/docs/hooks/${index}`;
        yield typeof name === 'string' && name
          ? member.fieldFact(pointer, name)
          : new Incomplete(`Expected a hook name at ${pointer}`);
      }
      return;
    }
    if (!isMapping(data) || !isMapping(data.scripts)) {
      yield new Incomplete('Expected an object at /scripts');
      return;
    }
    for (const [name, command] of Object.entries(data.scripts)) {
      if (!name || typeof command !== 'string') {
        yield new Incomplete(
          `Invalid script entry for ${JSON.stringify(name)}`,
        );
      }
      if (!name) {
        continue;
      }
      const pointer = name.replaceAll('~', '~0').replaceAll('/', '~1');
      yield member.keyFact(`/scripts/${pointer}`, name);
    }
  },
  *compare(sets, _options, declareDependencies) {
    declareDependencies({});
    for (const [source, target] of [
      ['hooks', 'scripts'],
      ['scripts', 'hooks'],
    ]) {
      const names = new Set(sets[target].facts.map((fact) => fact.value));
      const sources = sets[source].facts;
      for (const fact of sources) {
        if (!names.has(fact.value)) {
          yield fact.finding(`${String(fact.value)} missing from ${target}`, {
            requiresComplete: [target],
          });
        }
      }
    }
  },
});

await new Worker('project', '1.0.0', {
  operations,
  routes,
  'hook-scripts': hookScripts,
}).serve();
