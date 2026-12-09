import { type Invocation, Scalars, scalarRule, Worker } from '../src/worker.ts';

function options(value: Record<string, unknown>): { environments: string[] } {
  const environments = value.environments;
  if (
    !Array.isArray(environments) ||
    environments.length === 0 ||
    environments.length > 31 ||
    environments.some(
      (name) =>
        typeof name !== 'string' ||
        !/^[A-Za-z][A-Za-z0-9_]{0,31}$/.test(name) ||
        name === 'release',
    ) ||
    new Set(environments).size !== environments.length
  ) {
    throw new TypeError('environments must contain unique environment names');
  }
  return { environments };
}

function inputs({ environments }: ReturnType<typeof options>) {
  return {
    release: new Scalars({
      build: '$.release.build',
      date: '$.release.deploy_on',
    }),
    ...Object.fromEntries(
      environments.map((name) => [
        name,
        new Scalars({
          build: `$.environments.${name}.tested_build`,
          approved: `$.environments.${name}.approved`,
          expires: `$.environments.${name}.approval_expires`,
        }),
      ]),
    ),
  };
}

const isConversionFailure = (error: unknown) =>
  error instanceof TypeError || error instanceof RangeError;

export const testedBuild = scalarRule({
  options,
  inputs,
  async check(facts, { environments }) {
    const release = facts.field('release', 'build');
    const build = release.text();
    for (const environment of environments) {
      await facts.results.independent(
        environment,
        () => {
          const tested = facts.field(environment, 'build');
          if (tested.text() !== build) {
            facts.results.add(
              facts.finding(
                `${environment}: tests cover a different build from this release.`,
                tested,
                release,
              ),
            );
          }
        },
        isConversionFailure,
      );
    }
  },
});

export const deploymentApproval = scalarRule({
  options,
  inputs,
  async check(facts: Invocation, { environments }) {
    const deployment = facts.field('release', 'date');
    const deployOn = deployment.date();
    for (const environment of environments) {
      await facts.results.independent(
        environment,
        () => {
          const approval = facts.field(environment, 'approved');
          const expiry = facts.field(environment, 'expires');
          const approved = approval.boolean();
          const expires = expiry.date();
          if (!approved || expires < deployOn) {
            facts.results.add(
              facts.finding(
                `${environment}: approval must cover the deployment date.`,
                approval,
                expiry,
                deployment,
              ),
            );
          }
        },
        isConversionFailure,
      );
    }
  },
});

export const worker = new Worker('typescript-deployment', '1.0.0', {
  'tested-build': testedBuild,
  'deployment-approval': deploymentApproval,
});

if (import.meta.main) {
  await worker.serve();
}
