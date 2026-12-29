import { useEffect, useState } from 'react';
import { apiCall, errorMessage } from '../api';
import { isValidKebab } from '../format';
import { Modal } from './Modal';

interface NewSkillModalProps {
  open: boolean;
  libraryLabel: string;
  onClose: () => void;
  onCreated: (name: string) => void;
}

export function NewSkillModal({ open, libraryLabel, onClose, onCreated }: NewSkillModalProps) {
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [instructions, setInstructions] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      setName('');
      setDescription('');
      setInstructions('');
      setError(null);
      setBusy(false);
    }
  }, [open]);

  const trimmedName = name.trim();
  const nameInvalid = trimmedName.length > 0 && !isValidKebab(trimmedName);
  const canSubmit = isValidKebab(trimmedName) && description.trim().length > 0 && !busy;

  const submit = async () => {
    setError(null);
    if (!isValidKebab(trimmedName)) {
      setError('Name must be kebab-case, e.g. "citation-helper".');
      return;
    }
    if (!description.trim()) {
      setError('A short description is required — harnesses use it to decide when to load the skill.');
      return;
    }
    setBusy(true);
    try {
      const res = await apiCall<{ created?: boolean; name?: string }>('POST', '/api/skills/create', {
        name: trimmedName,
        description: description.trim(),
        instructions,
      });
      onCreated(res?.name || trimmedName);
      onClose();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      open={open}
      title="New skill"
      subtitle="Creates a canonical SKILL.md package inside your library."
      onClose={busy ? () => undefined : onClose}
      width={540}
      footer={
        <>
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" className="btn btn-primary" onClick={submit} disabled={!canSubmit}>
            {busy ? <span className="spinner spinner-sm" aria-hidden="true" /> : null}
            Create skill
          </button>
        </>
      }
    >
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          if (canSubmit) void submit();
        }}
      >
        <div className="field">
          <label className="field-label" htmlFor="new-skill-name">
            Name <span className="field-hint">kebab-case, matches the folder and frontmatter</span>
          </label>
          <input
            id="new-skill-name"
            data-autofocus
            className={`input mono ${nameInvalid ? 'is-invalid' : ''}`}
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="citation-helper"
            spellCheck={false}
            autoComplete="off"
          />
          {nameInvalid ? <p className="field-error">Use lowercase letters, digits and single hyphens only.</p> : null}
          <p className="field-hint-line">
            Created at <code className="mono">{libraryLabel || 'library'}/{trimmedName || 'my-skill'}/SKILL.md</code>
          </p>
        </div>
        <div className="field">
          <label className="field-label" htmlFor="new-skill-desc">
            Description
          </label>
          <input
            id="new-skill-desc"
            className="input"
            value={description}
            onChange={(event) => setDescription(event.target.value)}
            placeholder="What this skill does and when an agent should use it"
            autoComplete="off"
          />
        </div>
        <div className="field">
          <label className="field-label" htmlFor="new-skill-instructions">
            Instructions <span className="field-hint">optional Markdown body</span>
          </label>
          <textarea
            id="new-skill-instructions"
            className="textarea mono"
            rows={6}
            value={instructions}
            onChange={(event) => setInstructions(event.target.value)}
            placeholder={'# ' + (trimmedName || 'my-skill') + '\n\nStep-by-step guidance for the agent…'}
            spellCheck={false}
          />
        </div>
        {error ? (
          <div className="form-error" role="alert">
            {error}
          </div>
        ) : null}
        <button type="submit" hidden aria-hidden="true" tabIndex={-1} />
      </form>
    </Modal>
  );
}
