import { useEffect, useMemo, useState } from 'react';
import { apiCall, errorMessage } from '../api';
import type { Collection } from '../types';
import { CheckIcon } from '../icons';
import { Modal } from './Modal';

interface NewCollectionModalProps {
  open: boolean;
  librarySkills: string[];
  defaultSkills: string[];
  onClose: () => void;
  onSaved: (collections: Collection[], name: string) => void;
}

export function NewCollectionModal({
  open,
  librarySkills,
  defaultSkills,
  onClose,
  onSaved,
}: NewCollectionModalProps) {
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      setName('');
      setDescription('');
      setSelected(new Set(defaultSkills.length > 0 ? defaultSkills : librarySkills));
      setError(null);
      setBusy(false);
    }
    // defaultSkills reflects the staged selection at the moment the modal opens;
    // only reset the form on open so typing is never clobbered.
  }, [open]);

  const orderedSelected = useMemo(
    () => librarySkills.filter((skill) => selected.has(skill)),
    [librarySkills, selected],
  );
  const preselectedFromStaging = defaultSkills.length > 0;

  const toggle = (skill: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(skill)) next.delete(skill);
      else next.add(skill);
      return next;
    });
  };

  const canSubmit = name.trim().length > 0 && orderedSelected.length > 0 && !busy;

  const submit = async () => {
    setError(null);
    if (!name.trim()) {
      setError('Give the collection a name.');
      return;
    }
    if (orderedSelected.length === 0) {
      setError('Pick at least one skill for the collection.');
      return;
    }
    setBusy(true);
    try {
      const res = await apiCall<{ collections?: Collection[] }>('POST', '/api/collections/save', {
        name: name.trim(),
        description: description.trim(),
        skills: orderedSelected,
      });
      onSaved(Array.isArray(res?.collections) ? res.collections : [], name.trim());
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
      title="New collection"
      subtitle="Save a named skill selection you can apply to any harness."
      onClose={busy ? () => undefined : onClose}
      width={540}
      footer={
        <>
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" className="btn btn-primary" onClick={submit} disabled={!canSubmit}>
            {busy ? <span className="spinner spinner-sm" aria-hidden="true" /> : null}
            Save collection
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
        <div className="field-row">
          <div className="field">
            <label className="field-label" htmlFor="new-collection-name">
              Name
            </label>
            <input
              id="new-collection-name"
              data-autofocus
              className="input"
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="Research"
              autoComplete="off"
            />
          </div>
          <div className="field">
            <label className="field-label" htmlFor="new-collection-desc">
              Description <span className="field-hint">optional</span>
            </label>
            <input
              id="new-collection-desc"
              className="input"
              value={description}
              onChange={(event) => setDescription(event.target.value)}
              placeholder="What this set is for"
              autoComplete="off"
            />
          </div>
        </div>
        <div className="field">
          <div className="field-label-row">
            <span className="field-label">
              Skills <span className="field-hint">{orderedSelected.length} of {librarySkills.length} selected</span>
            </span>
            <span className="field-inline-actions">
              <button type="button" className="link-btn" onClick={() => setSelected(new Set(librarySkills))}>
                All
              </button>
              <button type="button" className="link-btn" onClick={() => setSelected(new Set())}>
                Clear
              </button>
            </span>
          </div>
          {preselectedFromStaging ? (
            <p className="field-hint-line">Pre-filled from the skills you staged to install.</p>
          ) : null}
          <div className="check-chip-grid">
            {librarySkills.map((skill) => {
              const checked = selected.has(skill);
              return (
                <button
                  key={skill}
                  type="button"
                  className={`check-chip ${checked ? 'is-checked' : ''}`}
                  onClick={() => toggle(skill)}
                  aria-pressed={checked}
                >
                  <span className={`check-box ${checked ? 'is-checked' : ''}`} aria-hidden="true">
                    {checked ? <CheckIcon size={11} /> : null}
                  </span>
                  <span className="mono">{skill}</span>
                </button>
              );
            })}
            {librarySkills.length === 0 ? <p className="muted-line">No library skills yet.</p> : null}
          </div>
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
