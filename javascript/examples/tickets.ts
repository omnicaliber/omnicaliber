import {
  type Enumerated,
  type Fetched,
  Fetcher,
  Worker,
} from '../src/worker.ts';

function capture(ticket: Record<string, unknown>, id: string): Fetched {
  const { title, kind, body } = ticket;
  const errors = ['title', 'kind', 'body']
    .filter((key) => typeof ticket[key] !== 'string')
    .map((key) => `Missing or invalid ticket ${key}`);
  const result: Fetched = {
    id,
    scope: 'Ticket kind, title and Markdown body, excluding comments',
    artifacts: [
      {
        name: 'metadata',
        format: 'json',
        content: JSON.stringify({
          title: typeof title === 'string' ? title : undefined,
          kind: typeof kind === 'string' ? kind : undefined,
        }),
      },
    ],
    errors,
  };
  if (typeof body === 'string') {
    result.artifacts.push({ name: 'body', format: 'md', content: body });
  }
  return result;
}

async function enumerate(url: string): Promise<Enumerated> {
  const target = new URL(url);
  if (
    target.protocol !== 'http:' ||
    target.hostname !== '127.0.0.1' ||
    target.pathname !== '/tickets.json' ||
    target.href !== `${target.origin}/tickets.json`
  ) {
    throw new Error('Expected the local ticket list');
  }
  const response = await fetch(target, {
    redirect: 'error',
    signal: AbortSignal.timeout(3000),
  });
  if (response.status !== 200) {
    throw new Error('Cannot read tickets');
  }
  const tickets: unknown = await response.json();
  if (!Array.isArray(tickets)) {
    throw new TypeError('Expected tickets');
  }
  const result: Enumerated = {
    scope: 'All tickets in the local list',
    items: [],
    errors: [],
  };
  for (const [index, ticket] of tickets.entries()) {
    if (
      typeof ticket?.id !== 'string' ||
      !/^[A-Z]+-[0-9]+$/.test(ticket.id) ||
      typeof ticket.revision !== 'string' ||
      !ticket.revision.trim()
    ) {
      result.errors.push(`Invalid ticket at position ${index + 1}`);
      continue;
    }
    result.items.push({
      id: ticket.id,
      url: `${target.origin}/tickets/${ticket.id}`,
      revision: ticket.revision,
      evidence: capture(ticket, ticket.id),
    });
  }
  return result;
}

async function fetchTicket(url: string): Promise<Fetched> {
  const target = new URL(url);
  if (!/^\/tickets\/[A-Z]+-[0-9]+$/.test(target.pathname)) {
    throw new Error('Expected a ticket URL');
  }
  const list = await enumerate(new URL('/tickets.json', target).href);
  const matches = list.items.filter((item) => item.url === url);
  if (matches.length !== 1 || !matches[0].evidence || list.errors.length > 0) {
    throw new Error('Cannot identify one ticket');
  }
  return matches[0].evidence;
}

await new Worker('board', '1.0.0', {
  ticket: new Fetcher({ fetch: fetchTicket, enumerate }),
}).serve();
