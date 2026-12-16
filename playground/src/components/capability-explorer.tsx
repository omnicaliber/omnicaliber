import { useState } from 'preact/hooks';
import {
  documentation,
  repository,
  type WalkthroughId,
  walkthroughs,
} from '../showcase';

export function CapabilityWalkthrough({
  selected,
}: {
  selected: WalkthroughId;
}) {
  const [workflow, setWorkflow] = useState(selected);
  const item = walkthroughs[workflow];
  return (
    <section class="walkthrough" aria-labelledby="walkthrough-title">
      <label>
        Native workflow{' '}
        <select
          value={workflow}
          onChange={(event) =>
            setWorkflow(event.currentTarget.value as WalkthroughId)
          }
        >
          {Object.entries(walkthroughs).map(([id, entry]) => (
            <option key={id} value={id}>
              {entry.label}
            </option>
          ))}
        </select>
      </label>
      <div class="walkthrough-heading">
        <div>
          <h2 id="walkthrough-title">{item.title}</h2>
          <p>{item.description}</p>
        </div>
        <p class="execution-note">
          Native workflow reference. The commands below run outside this
          browser.
        </p>
      </div>
      <p class="format-list">{item.formats}</p>
      <div class="walkthrough-grid">
        <div class="example-artifact">
          <h3>{item.example}</h3>
          {'image' in item && (
            <img
              src={item.image}
              alt="Repository pie-chart fixture used to demonstrate visual chart review"
            />
          )}
          <pre>{item.source}</pre>
          {'download' in item && (
            <p>
              <a href={item.download} download>
                {item.downloadLabel}
              </a>
            </p>
          )}
          {'policy' in item && (
            <details>
              <summary>View example policy</summary>
              <pre>{item.policy}</pre>
            </details>
          )}
        </div>
        <div class="evidence-guide">
          <h3>What to look for</h3>
          <p>{item.observation}</p>
          <h3>Evidence retained</h3>
          <ul>
            {item.evidence.map((evidence) => (
              <li key={evidence}>{evidence}</li>
            ))}
          </ul>
          <h3>Run it locally</h3>
          <p>{item.requirement}</p>
          <pre class="example-command">
            <code>{item.command}</code>
          </pre>
          <p class="hint">
            Source links require repository access. Run commands that use
            repository files from the checkout root.
          </p>
          <a href={`${repository}${item.path}`}>Read the example source</a>
          {' · '}
          <a href={`${documentation}how-to/build-cli/`}>Local setup guide</a>
        </div>
      </div>
    </section>
  );
}
