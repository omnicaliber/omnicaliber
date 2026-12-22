import { useState } from 'preact/hooks';
import {
  applicability,
  applicableFiles,
  neededServices,
  optionsFor,
  requiresModel,
  ruleScope,
  shortName,
} from '../checks';
import type { CatalogRule } from '../types';
import type { Playground } from '../use-playground';
import { AIProviderStates } from './local-ai-status';
import { RulePolicy } from './rule-policy';
import { RemoteControls } from './settings';
import { SettingsDrawer } from './settings-drawer';

export function ChecksPanel({ model }: { model: Playground }) {
  const [drawer, setDrawer] = useState<string>();
  const [search, setSearch] = useState('');
  const [showNonApplicable, setShowNonApplicable] = useState(false);
  const selectedRule = model.catalog.find((rule) => rule.id === drawer);
  const applicable = model.catalog.filter(
    (rule) => applicableFiles(rule, model.files).length,
  );
  const active = applicable.filter(
    (rule) =>
      model.settings.enabled.includes(rule.id) &&
      !Object.hasOwn(model.validation, rule.id) &&
      (!requiresModel(rule) || model.hasDecisionProvider),
  );
  const query = search.trim().toLowerCase();
  const visibleRules = model.catalog.filter(
    (rule) =>
      (showNonApplicable || applicableFiles(rule, model.files).length > 0) &&
      `${shortName(rule.id)} ${rule.summary} ${ruleScope(rule)} ${rule.suite} ${rule.maturity}`
        .toLowerCase()
        .includes(query),
  );

  return (
    <section class="checks-panel" aria-labelledby="checks-heading">
      <div class="panel-heading">
        <h2 id="checks-heading">Checks</h2>
        <AIProviderStates
          model={model}
          onConfigure={() => setDrawer('openrouter')}
        />
        {model.catalog.length > 0 && (
          <span>
            {active.length} active {active.length === 1 ? 'check' : 'checks'}
          </span>
        )}
        <button
          type="button"
          id="openrouter-settings"
          aria-haspopup="dialog"
          onClick={() => setDrawer('openrouter')}
        >
          AI settings
        </button>
      </div>
      {model.catalogError && <p role="alert">{model.catalogError}</p>}
      {model.catalog.length === 0 && !model.catalogError && (
        <p role="status">Loading checks…</p>
      )}
      <details class="check-picker">
        <summary>Choose and configure checks</summary>
        <p class="hint">
          Local checks start with example settings. Search by name, suite or
          maturity. Use the settings icons to adjust a check.
        </p>
        <div class="check-filters">
          <label class="check-search">
            <span class="sr-only">Find a check</span>
            <svg
              aria-hidden="true"
              width="18"
              height="18"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
            >
              <circle cx="10.5" cy="10.5" r="6.5" />
              <path d="m16 16 4 4" />
            </svg>
            <input
              type="search"
              value={search}
              placeholder="Search checks…"
              onInput={(event) => setSearch(event.currentTarget.value)}
            />
          </label>
          <label class="check-filter-toggle">
            <input
              type="checkbox"
              role="switch"
              aria-checked={showNonApplicable}
              checked={showNonApplicable}
              onChange={(event) =>
                setShowNonApplicable(event.currentTarget.checked)
              }
            />
            Show non-applicable
          </label>
          <span role="status">
            {visibleRules.length} of {model.catalog.length} checks
          </span>
        </div>
        {model.catalog.length > 0 && visibleRules.length === 0 && (
          <p class="hint">No checks match these filters.</p>
        )}
        <div class="check-list">
          {visibleRules.map((rule) => (
            <CheckRow
              key={rule.id}
              rule={rule}
              model={model}
              onConfigure={() => setDrawer(rule.id)}
            />
          ))}
        </div>
      </details>
      {Object.keys(model.validation).length > 0 && (
        <p role="alert">
          Fix the configuration errors in Checks before running.
        </p>
      )}

      {drawer && (
        <SettingsDrawer
          title={
            selectedRule
              ? `Configure ${shortName(selectedRule.id)}`
              : 'AI settings'
          }
          onClose={() => setDrawer(undefined)}
        >
          {selectedRule ? (
            <CheckConfig
              key={selectedRule.id}
              rule={selectedRule}
              model={model}
            />
          ) : (
            <RemoteControls model={model} />
          )}
        </SettingsDrawer>
      )}
    </section>
  );
}

function CheckRow({
  rule,
  model,
  onConfigure,
}: {
  rule: CatalogRule;
  model: Playground;
  onConfigure: () => void;
}) {
  const files = applicableFiles(rule, model.files);
  const enabled = model.settings.enabled.includes(rule.id);
  const blocked = requiresModel(rule) && !model.hasDecisionProvider;
  const error = model.validation[rule.id];
  let state = enabled ? 'Active' : 'Off';
  if (enabled && error) {
    state = 'Needs configuration';
  }
  if (blocked) {
    state =
      model.resolvedProvider === 'openrouter'
        ? 'Unavailable · configure an OpenRouter key in AI settings'
        : 'Unavailable · set up local AI in AI settings';
  }
  if (files.length === 0) {
    state = 'Not applicable';
  }
  return (
    <div
      class={`check-row ${blocked || files.length === 0 ? 'not-applicable' : ''}`}
      key={rule.id}
      data-rule={rule.id}
    >
      <div class="check-main">
        <label>
          <input
            type="checkbox"
            value={rule.id}
            checked={enabled}
            disabled={(files.length === 0 && !enabled) || blocked || model.busy}
            onChange={(event) =>
              model.updateSettings({
                enabled: event.currentTarget.checked
                  ? [...model.settings.enabled, rule.id]
                  : model.settings.enabled.filter((id) => id !== rule.id),
              })
            }
          />
          <span class="check-name">{shortName(rule.id)}</span>
        </label>
        <span
          class={`check-state ${enabled && !blocked && files.length > 0 ? 'active' : ''}`}
        >
          {state}
        </span>
        <button
          type="button"
          class={`configure-check ${error ? 'needs-attention' : ''}`}
          onClick={onConfigure}
          aria-haspopup="dialog"
          aria-label={`Configure ${shortName(rule.id)}${error ? ' · needs attention' : ''}`}
          title={`Configure ${shortName(rule.id)}`}
        >
          <svg
            aria-hidden="true"
            width="20"
            height="20"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.7"
            stroke-linecap="round"
          >
            <path d="M4 7h5m4 0h7M4 17h9m4 0h3" />
            <circle cx="11" cy="7" r="2" />
            <circle cx="15" cy="17" r="2" />
          </svg>
        </button>
      </div>
      <p class="rule-scope">Applies to: {ruleScope(rule)}</p>
      {rule.services.length > 0 && (
        <p class="rule-scope">Needs: {neededServices(rule)}</p>
      )}
      <p>{rule.summary}</p>
      {rule.id === 'omnicaliber/no-em-dash' && (
        <p class="hint">Alternative to Em Dash Frequency; off by default.</p>
      )}
      {files.length === 0 ? (
        <p class="hint">{applicability(rule, model.file)}</p>
      ) : (
        model.files.length > 1 && (
          <details class="check-files">
            <summary>
              Applies to {files.length} of {model.files.length} files
            </summary>
            <ul>
              {model.files.map((file) => (
                <li key={file.id}>
                  {file.name}: {applicability(rule, file) ?? 'Applicable'}
                </li>
              ))}
            </ul>
          </details>
        )
      )}
      {rule.id === 'omnicaliber/fact-check' && (
        <p class="hint">
          Claim evaluation uses the selected decision model without web
          evidence.
        </p>
      )}
    </div>
  );
}

function CheckConfig({
  rule,
  model,
}: {
  rule: CatalogRule;
  model: Playground;
}) {
  const hasOptions =
    Object.keys((rule.options_schema.properties ?? {}) as object).length > 0;
  const error = model.validation[rule.id];
  return (
    <div class="check-configuration">
      <p class="rule-scope">Applies to: {ruleScope(rule)}</p>
      <p>{rule.summary}</p>
      <p class="rule-origin">
        Suite: {rule.suite} · {rule.maturity}
        <br />
        Maintainer: {rule.maintainer} · Attribution: {rule.attribution}
      </p>
      <p class="hint">
        Changes apply immediately. Close this drawer to run checks.
      </p>
      <code>{rule.id}</code>
      {hasOptions && (
        <>
          <p class="hint">
            Prefilled with example settings. Adjust them for your content.
          </p>
          <label>
            Options (JSON)
            <textarea
              aria-label={`Options for ${rule.id}`}
              spellcheck={false}
              disabled={model.busy}
              value={optionsFor(rule, model.settings)}
              onInput={(event) =>
                model.updateSettings({
                  options: {
                    ...model.settings.options,
                    [rule.id]: event.currentTarget.value,
                  },
                })
              }
            />
          </label>
          {error && (
            <p role="alert" class="configuration-error">
              {error}
            </p>
          )}
          <details>
            <summary>Option schema and field descriptions</summary>
            <pre>{JSON.stringify(rule.options_schema, null, 2)}</pre>
          </details>
        </>
      )}
      {!rule.id.startsWith('browser/') && (
        <RulePolicy
          model={model}
          id={rule.id}
          severity={rule.severity}
          confidence={rule.supports_confidence_threshold}
        />
      )}
    </div>
  );
}
