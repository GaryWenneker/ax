import { useEffect, useState } from 'react';
import { fetchPolicySkill, savePolicySkill } from '../policyApi';
import PolicyBodyCard from './PolicyBodyCard';
import ModalShell from './ModalShell';
import PolicyChipField, { suggestTags } from './PolicyChipField';
import { useItemLinks } from './LinkedBody';
import PolicyRevisionHistory from './PolicyRevisionHistory';
import PolicyPropertiesEditor from './PolicyPropertiesEditor';
import { PageCardBody, PageRow } from './ui/PageLayout';
import { Spinner } from './ui/Spinner';
import { SKILL_PROPERTY_RESERVED } from '../lib/policyProperties';
import { POLICY_SCOPES, type SkillFrontmatter } from '../policyTypes';
import { SKILL_GROUPS, resolveSkillGroup } from '../skillGroups';
import SettingsSelect from './ui/SettingsSelect';
import { cleanPolicyList } from '../lib/policyList';
import { usePolicyDoc } from '../hooks/usePolicyDoc';

interface Props {
  skillName: string;
  origin?: string;
  projectId?: number;
  onClose: () => void;
  onSaved?: () => void;
  /** Open the properties popup as soon as this skill is shown. */
  openProperties?: boolean;
  propertiesTick?: number;
  /** Called with true while the editor holds changes that are not saved yet. */
  onDirtyChange?: (dirty: boolean) => void;
}

function normalizeSkillFm(fm: SkillFrontmatter): SkillFrontmatter {
  return {
    ...fm,
    alwaysApply: !!fm.alwaysApply,
    enabled: fm.enabled !== false,
    triggers: fm.triggers ?? [],
    tags: fm.tags ?? [],
    scope: fm.scope || 'project',
    status: fm.status || 'approved',
    group: resolveSkillGroup(fm.group, fm.name, fm.tags ?? []),
  };
}

const skillLists = (fm: SkillFrontmatter) => [fm.triggers, fm.tags];

export default function PolicySkillInlineWorkspace({ skillName, origin, projectId, onClose, onSaved, openProperties = false, propertiesTick = 0, onDirtyChange }: Props) {
  const doc = usePolicyDoc({
    itemId: skillName,
    origin,
    projectId,
    load: () => fetchPolicySkill(skillName, { origin, projectId }),
    normalize: normalizeSkillFm,
    listsOf: skillLists,
    onSaved,
    onDirtyChange,
  });
  const { fm, setFm, body, setBody, loading, saving, error, reveal } = doc;
  const [triggers = [], tags = []] = doc.lists;
  const setTriggers = (v: string[]) => doc.setList(0, v);
  const setTags = (v: string[]) => doc.setList(1, v);
  const links = useItemLinks('skill', skillName, origin, body, doc.savedTick);
  const [propsOpen, setPropsOpen] = useState(openProperties);

  useEffect(() => {
    if (openProperties) setPropsOpen(true);
  }, [openProperties, skillName, propertiesTick]);

  function save() {
    return doc.save(async (fm) => {
      const savedTags = cleanPolicyList(tags);
      if (savedTags.length === 0) return 'At least one tag is required so skills can be filtered in the list.';
      const frontmatter: SkillFrontmatter = {
        ...fm,
        enabled: fm.enabled !== false,
        triggers: cleanPolicyList(triggers),
        tags: savedTags,
      };
      await savePolicySkill(skillName, frontmatter, body, { origin, projectId });
    });
  }

  return (
    <div className="policy-inline-workspace" role="complementary" aria-label={skillName}>
      <div className="policy-inline-workspace-toolbar">
        <button type="button" className="policy-rule-detail-back" onClick={onClose}>
          ← Back
        </button>
        <span key={skillName} className={`policy-inline-workspace-title mono${reveal ? ' policy-inline-reveal' : ''}`}>
          {skillName}
        </span>
        <div className="policy-inline-workspace-actions">
          {origin === 'global' ? null : (
          <PolicyRevisionHistory
            kind="skill"
            itemId={skillName}
            onRestored={doc.reload}
          />
          )}
          <button type="button" className="btn primary" disabled={saving || loading || !fm} onClick={() => void save()}>
            {saving ? 'Saving…' : 'Save'}
          </button>
        </div>
      </div>
      {error ? <p className="settings-toast settings-toast--err policy-inline-workspace-error">{error}</p> : null}
      {loading ? (
        <div className="policy-rule-detail-loading">
          <Spinner />
          <span className="muted">Loading skill…</span>
        </div>
      ) : fm ? (
        <div key={skillName} className={`policy-inline-workspace-grid policy-inline-workspace-grid--editor${reveal ? ' policy-inline-reveal' : ''}`}>
          {propsOpen && (
          <ModalShell title="Properties" subtitle={fm.name} size="full" onClose={() => setPropsOpen(false)} footer={<button type="button" className="btn primary" onClick={() => setPropsOpen(false)}>Done</button>}>
          <div className="policy-inline-pane policy-inline-pane--props">
            <PageCardBody>
              <PageRow title="Name">
                <input className="settings-input" value={fm.name} disabled />
              </PageRow>
              <PageRow title="Enabled">
                <button
                  type="button"
                  className={`settings-toggle${fm.enabled !== false ? ' on' : ''}`}
                  onClick={() => setFm({ ...fm, enabled: fm.enabled === false })}
                  aria-pressed={fm.enabled !== false}
                >
                  <span className="settings-toggle-thumb" />
                </button>
              </PageRow>
              <PageRow title="Always apply" description="Inject on every agent turn, including empty prompts.">
                <button
                  type="button"
                  className={`settings-toggle${fm.alwaysApply ? ' on' : ''}`}
                  onClick={() => setFm({ ...fm, alwaysApply: !fm.alwaysApply })}
                  aria-pressed={!!fm.alwaysApply}
                >
                  <span className="settings-toggle-thumb" />
                </button>
              </PageRow>
              <PageRow title="Description">
                <textarea
                  className="settings-input"
                  rows={6}
                  value={fm.description}
                  onChange={(e) => setFm({ ...fm, description: e.target.value })}
                  style={{ resize: 'vertical' }}
                />
              </PageRow>
              <PageRow title="Scope">
                <SettingsSelect
                  className="settings-select"
                  value={fm.scope || 'project'}
                  onChange={(e) => setFm({ ...fm, scope: e.target.value })}
                >
                  {POLICY_SCOPES.map((s) => (
                    <option key={s.value} value={s.value}>
                      {s.label}
                    </option>
                  ))}
                </SettingsSelect>
              </PageRow>
              <PageRow title="Storage" description="Override project default, or leave empty to inherit.">
                <SettingsSelect
                  className="settings-select"
                  value={fm.storage ?? ''}
                  onChange={(e) =>
                    setFm({
                      ...fm,
                      storage: e.target.value
                        ? (e.target.value as 'files' | 'database')
                        : null,
                    })
                  }
                >
                  <option value="">Project default</option>
                  <option value="files">Files (MD)</option>
                  <option value="database">Database</option>
                </SettingsSelect>
              </PageRow>
              <PageRow title="Source" description="External path or root:id/skills/…/SKILL.md.">
                <input
                  className="settings-input"
                  value={fm.source ?? ''}
                  onChange={(e) => setFm({ ...fm, source: e.target.value || null })}
                  placeholder="root:team-shared/skills/foo/SKILL.md"
                />
              </PageRow>
              <PageRow title="Root id" description="Write under a configured policy.roots mount.">
                <input
                  className="settings-input"
                  value={fm.rootId ?? ''}
                  onChange={(e) => setFm({ ...fm, rootId: e.target.value || null })}
                  placeholder="team-shared"
                />
              </PageRow>
              <PageRow title="Group" description="Catalog folder on the Skills list.">
                <SettingsSelect
                  className="settings-select"
                  value={fm.group || 'ungrouped'}
                  onChange={(e) => setFm({ ...fm, group: e.target.value })}
                  aria-label="Skill group"
                >
                  {SKILL_GROUPS.map((g) => (
                    <option key={g.id} value={g.id}>{g.label}</option>
                  ))}
                </SettingsSelect>
              </PageRow>
              <PageRow title="Priority">
                <input
                  className="settings-input settings-input--narrow"
                  type="number"
                  value={fm.priority}
                  onChange={(e) => setFm({ ...fm, priority: Number(e.target.value) })}
                />
              </PageRow>
              <PageRow title="Triggers">
                <PolicyChipField label="Triggers" values={triggers} suggestions={['implement', 'review', 'test', 'mcp', 'preflight', 'always', 'never']} onChange={setTriggers} />
              </PageRow>
              <PageRow title="Tags">
                <div className="policy-chips">
                  <button type="button" className="btn" onClick={() => setTags([...tags, ...suggestTags(body, fm.name, tags)])}>Autotag</button>
                  <PolicyChipField label="Tags" values={tags} suggestions={['policy', 'mcp', 'frontend', 'security', 'testing', 'docs']} onChange={setTags} />
                </div>
              </PageRow>
              <PageRow title="Context task">
                <input
                  className="settings-input"
                  value={fm.contextTask ?? ''}
                  onChange={(e) => setFm({ ...fm, contextTask: e.target.value || undefined })}
                />
              </PageRow>
              <PolicyPropertiesEditor
                key={skillName}
                description="Extra keys sent with this skill in preflight. Built-in fields stay in the rows above."
                properties={fm.properties}
                reserved={SKILL_PROPERTY_RESERVED}
                onChange={(properties) => setFm({ ...fm, properties })}
              />
            </PageCardBody>
          </div>
          </ModalShell>
          )}
          <PolicyBodyCard title="Skill body" body={body} onChange={setBody} links={links} selfKey={`skill:${origin ?? 'project'}:${skillName}`} onProperties={() => setPropsOpen(true)} />
        </div>
      ) : null}
    </div>
  );
}
