import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  FolderGit2,
  History,
  Pencil,
  Plus,
  Trash2,
  X,
} from 'lucide-react';
import { useEscapeLayer } from '../../hooks/useEscapeLayer';
import {
  DEFAULT_PROJECT_COLOR,
  HUD_LIMITS,
  PROJECT_COLORS,
} from '../../lib/constants';
import type {
  ProjectStatus,
  ProjectSummaryDto,
  ProjectUpdateInput,
} from '../../types/hud';
import { IconButton } from '../ui/IconButton';
import { ProjectDot } from '../ui/ProjectDot';

export interface ProjectStripProps {
  projects: ProjectSummaryDto[];
  activeProjectId: string | null;
  onSelectProject: (id: string) => void;
  onCreateProject: (name: string, color: string) => Promise<unknown> | void;
  onUpdateProject: (input: ProjectUpdateInput) => Promise<unknown> | void;
  onSetWorkspacePath?: (
    id: string,
    workspacePath: string | null,
  ) => Promise<ProjectSummaryDto | null> | void;
  onDeleteProject: (id: string) => Promise<unknown> | void;
  onOpenSwitcher?: () => void;
  activityOpen?: boolean;
  onToggleActivity?: () => void;
}

const STATUS_ORDER: Record<ProjectStatus, number> = {
  active: 0,
  paused: 1,
  done: 2,
};

const STATUS_META: Record<
  ProjectStatus,
  { label: string; badgeClass: string }
> = {
  active: {
    label: 'Active',
    badgeClass:
      'border-[rgba(16,185,129,0.28)] bg-[rgba(16,185,129,0.12)] text-[#6ee7b7]',
  },
  paused: {
    label: 'Paused',
    badgeClass:
      'border-[rgba(255,255,255,0.10)] bg-[rgba(255,255,255,0.05)] text-[var(--text-secondary)]',
  },
  done: {
    label: 'Done',
    badgeClass:
      'border-[rgba(100,116,139,0.25)] bg-[rgba(100,116,139,0.10)] text-[var(--text-muted)]',
  },
};

const MAX_VISIBLE_TABS = 3;

export function ProjectStrip({
  projects,
  activeProjectId,
  onSelectProject,
  onCreateProject,
  onUpdateProject,
  onSetWorkspacePath,
  onDeleteProject,
  onOpenSwitcher,
  activityOpen = false,
  onToggleActivity,
}: ProjectStripProps) {
  const [managerOpen, setManagerOpen] = useState(false);
  const [creatorOpen, setCreatorOpen] = useState(false);

  // Inline create state
  const [newName, setNewName] = useState('');
  const [newColor, setNewColor] = useState<string>(DEFAULT_PROJECT_COLOR);
  const [createError, setCreateError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  // Inline edit state inside manager popover
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editName, setEditName] = useState('');
  const [editColor, setEditColor] = useState<string>(DEFAULT_PROJECT_COLOR);
  const [editStatus, setEditStatus] = useState<ProjectStatus>('active');
  const [editWorkspacePath, setEditWorkspacePath] = useState('');

  // Inline delete confirmation state inside manager popover
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  const createInputRef = useRef<HTMLInputElement>(null);

  const sortedProjects = useMemo(() => {
    return [...projects].sort((a, b) => {
      const statusDiff = STATUS_ORDER[a.status] - STATUS_ORDER[b.status];
      if (statusDiff !== 0) {
        return statusDiff;
      }
      return a.sortOrder - b.sortOrder;
    });
  }, [projects]);

  const visibleTabs = useMemo(() => {
    const initial = sortedProjects.slice(0, MAX_VISIBLE_TABS);
    if (
      activeProjectId &&
      !initial.some((project) => project.id === activeProjectId)
    ) {
      const activeProject = sortedProjects.find(
        (project) => project.id === activeProjectId,
      );
      if (activeProject) {
        if (initial.length >= MAX_VISIBLE_TABS) {
          return [...initial.slice(0, MAX_VISIBLE_TABS - 1), activeProject];
        }
        return [...initial, activeProject];
      }
    }
    return initial;
  }, [sortedProjects, activeProjectId]);

  const groupedProjects = useMemo(() => {
    const groups: Record<ProjectStatus, ProjectSummaryDto[]> = {
      active: [],
      paused: [],
      done: [],
    };
    for (const project of sortedProjects) {
      groups[project.status].push(project);
    }
    return groups;
  }, [sortedProjects]);

  useEffect(() => {
    if (creatorOpen) {
      createInputRef.current?.focus();
    }
  }, [creatorOpen]);

  useEscapeLayer(managerOpen || creatorOpen, () => {
    if (editingId !== null) {
      setEditingId(null);
    } else if (confirmDeleteId !== null) {
      setConfirmDeleteId(null);
    } else if (creatorOpen) {
      setCreatorOpen(false);
      setCreateError(null);
    } else {
      setManagerOpen(false);
    }
  });

  const handleToggleManager = () => {
    setManagerOpen((prev) => {
      const next = !prev;
      if (next) {
        setCreatorOpen(false);
        setEditingId(null);
        setConfirmDeleteId(null);
      }
      return next;
    });
  };

  const handleToggleCreator = () => {
    setCreatorOpen((prev) => {
      const next = !prev;
      if (next) {
        setManagerOpen(false);
        setCreateError(null);
      }
      return next;
    });
  };

  const handleCreateSubmit = async () => {
    const trimmed = newName.trim();
    if (!trimmed) {
      setCreateError('Enter a project name');
      createInputRef.current?.focus();
      return;
    }
    setSubmitting(true);
    setCreateError(null);
    try {
      await onCreateProject(trimmed, newColor);
      setNewName('');
      setNewColor(DEFAULT_PROJECT_COLOR);
      setCreatorOpen(false);
    } finally {
      setSubmitting(false);
    }
  };

  const startEditing = (project: ProjectSummaryDto) => {
    setConfirmDeleteId(null);
    setEditingId(project.id);
    setEditName(project.name);
    setEditColor(project.color);
    setEditStatus(project.status);
    setEditWorkspacePath(project.workspacePath ?? '');
  };

  const handleSaveEdit = async (project: ProjectSummaryDto) => {
    const trimmed = editName.trim();
    if (!trimmed) {
      return;
    }
    setSubmitting(true);
    try {
      const updatedProject = await onUpdateProject({
        id: project.id,
        name: trimmed,
        color: editColor,
        status: editStatus,
      });
      if (updatedProject === null) {
        return;
      }

      if (onSetWorkspacePath) {
        const nextWorkspace = editWorkspacePath.trim() || null;
        const prevWorkspace = project.workspacePath?.trim() || null;
        if (nextWorkspace !== prevWorkspace) {
          const bound = await onSetWorkspacePath(project.id, nextWorkspace);
          if (bound === null) {
            return;
          }
        }
      }

      setEditingId(null);
    } finally {
      setSubmitting(false);
    }
  };

  const handleConfirmDelete = async (projectId: string) => {
    setSubmitting(true);
    try {
      await onDeleteProject(projectId);
      setConfirmDeleteId(null);
      if (editingId === projectId) {
        setEditingId(null);
      }
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="shrink-0">
      <div className="flex items-center gap-[5px] px-3 pt-[9px] pb-[6px]">
        <div className="flex min-w-0 flex-1 items-center gap-[5px] overflow-hidden">
          {visibleTabs.map((project) => {
            const isActive = project.id === activeProjectId;
            return (
              <button
                key={project.id}
                type="button"
                onClick={() => {
                  onSelectProject(project.id);
                  setManagerOpen(false);
                }}
                title={`${project.name} (${project.openTaskCount} open ${project.openTaskCount === 1 ? 'task' : 'tasks'})`}
                className={`inline-flex min-w-0 max-w-[116px] cursor-pointer items-center gap-[5px] rounded-[6px] border px-2 py-[3px] text-[11px] transition-colors ${
                  isActive
                    ? 'border-[rgba(255,255,255,0.16)] bg-[var(--surface-active)] font-semibold text-[var(--text-primary)]'
                    : 'border-[rgba(255,255,255,0.06)] bg-transparent font-medium text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
                }`}
              >
                <ProjectDot color={project.color} size="md" />
                <span className="truncate">{project.name}</span>
              </button>
            );
          })}
        </div>

        <button
          type="button"
          onClick={handleToggleManager}
          aria-expanded={managerOpen}
          title="Manage projects (Active / Paused / Done)"
          className={`inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-[6px] border px-2 py-[3px] text-[11px] font-medium transition-colors ${
            managerOpen
              ? 'border-[var(--amber-border)] bg-[var(--amber-dim)] text-[var(--amber-light)]'
              : 'border-[rgba(255,255,255,0.06)] bg-transparent text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
          }`}
        >
          <span>•••</span>
          {projects.length > MAX_VISIBLE_TABS && (
            <span className="hud-tabular font-mono text-[9.5px] opacity-80">
              {projects.length}
            </span>
          )}
        </button>

        <button
          type="button"
          onClick={handleToggleCreator}
          aria-expanded={creatorOpen}
          aria-label="New Project"
          title="New Project"
          className={`inline-flex h-[24px] w-[24px] shrink-0 cursor-pointer items-center justify-center rounded-[6px] border border-dashed text-[11px] transition-colors ${
            creatorOpen
              ? 'border-[var(--amber-border)] bg-[var(--amber-dim)] text-[var(--amber-light)]'
              : 'border-[rgba(255,255,255,0.14)] bg-transparent text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
          }`}
        >
          <Plus className="h-3 w-3" strokeWidth={2.2} />
        </button>

        {onToggleActivity && activeProjectId ? (
          <button
            type="button"
            onClick={() => {
              setManagerOpen(false);
              setCreatorOpen(false);
              onToggleActivity();
            }}
            aria-expanded={activityOpen}
            aria-label="Toggle activity log"
            title="Project Activity Log"
            className={`inline-flex h-[24px] w-[24px] shrink-0 cursor-pointer items-center justify-center rounded-[6px] border text-[11px] transition-colors ${
              activityOpen
                ? 'border-[var(--amber-border)] bg-[var(--amber-dim)] text-[var(--amber-light)]'
                : 'border-[rgba(255,255,255,0.06)] bg-transparent text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
            }`}
          >
            <History className="h-3 w-3" strokeWidth={2} />
          </button>
        ) : null}
      </div>

      {creatorOpen && (
        <div className="mx-3 mb-2 rounded-[7px] border border-[var(--hud-border-strong)] bg-[var(--surface-context-solid)] p-2.5">
          <div className="mb-2 flex items-center justify-between">
            <span className="text-[10.5px] font-semibold uppercase tracking-[0.06em] text-[var(--text-secondary)]">
              New Project
            </span>
            <IconButton
              size="xs"
              label="Close new project form"
              onClick={() => {
                setCreatorOpen(false);
                setCreateError(null);
              }}
            >
              <X className="h-3 w-3" />
            </IconButton>
          </div>

          <input
            ref={createInputRef}
            type="text"
            value={newName}
            maxLength={HUD_LIMITS.PROJECT_NAME_MAX}
            placeholder="Project name (e.g. Payment Gateway)..."
            onChange={(event) => {
              setNewName(event.target.value);
              if (createError) {
                setCreateError(null);
              }
            }}
            onKeyDown={(event) => {
              if (event.key === 'Enter') {
                event.preventDefault();
                void handleCreateSubmit();
              }
            }}
            className="mb-2 w-full rounded-[5px] border border-[rgba(255,255,255,0.10)] bg-[#0f1216] px-2 py-1.5 text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--amber-border)] focus:outline-none"
          />

          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5" role="radiogroup" aria-label="Project color">
              {PROJECT_COLORS.map((option) => {
                const selected = newColor.toUpperCase() === option.hex.toUpperCase();
                return (
                  <button
                    key={option.id}
                    type="button"
                    role="radio"
                    aria-checked={selected}
                    aria-label={option.label}
                    title={option.label}
                    onClick={() => setNewColor(option.hex)}
                    className="inline-flex h-5 w-5 cursor-pointer items-center justify-center rounded-full hover:bg-white/5"
                  >
                    <ProjectDot color={option.hex} size="lg" ring={selected} />
                  </button>
                );
              })}
            </div>

            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => {
                  setCreatorOpen(false);
                  setCreateError(null);
                }}
                className="cursor-pointer rounded-[5px] px-2 py-1 text-[11px] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={submitting}
                onClick={() => void handleCreateSubmit()}
                className="cursor-pointer rounded-[5px] border border-[var(--amber-border)] bg-[var(--amber-dim)] px-2.5 py-1 text-[11px] font-semibold text-[var(--amber-light)] hover:bg-[rgba(245,158,11,0.24)] disabled:opacity-50"
              >
                Create
              </button>
            </div>
          </div>

          {createError && (
            <p className="mt-1.5 text-[10.5px] text-[var(--danger)]">
              {createError}
            </p>
          )}
        </div>
      )}

      {managerOpen && (
        <div
          role="region"
          aria-label="Manage Projects"
          className="mx-3 mb-2 overflow-hidden rounded-[7px] border border-[var(--hud-border-strong)] bg-[var(--surface-context-solid)]"
        >
          <div className="flex items-center justify-between border-b border-[var(--hud-border-subtle)] px-2.5 py-1.5">
            <span className="hud-tabular text-[10.5px] font-semibold uppercase tracking-[0.06em] text-[var(--text-secondary)]">
              Manage Projects ({projects.length})
            </span>
            <div className="flex items-center gap-1">
              {onOpenSwitcher && (
                <button
                  type="button"
                  onClick={() => {
                    setManagerOpen(false);
                    onOpenSwitcher();
                  }}
                  className="cursor-pointer rounded-[4px] border border-[rgba(255,255,255,0.08)] bg-[rgba(255,255,255,0.03)] px-1.5 py-[1px] font-mono text-[9.5px] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
                >
                  Switcher
                </button>
              )}
              <IconButton
                size="xs"
                label="Close project manager"
                onClick={() => {
                  setManagerOpen(false);
                  setEditingId(null);
                  setConfirmDeleteId(null);
                }}
              >
                <X className="h-3 w-3" />
              </IconButton>
            </div>
          </div>

          <div className="flex max-h-[216px] flex-col gap-1 overflow-y-auto p-1.5">
            {projects.length === 0 ? (
              <div className="px-2 py-3 text-center text-[11.5px] text-[var(--text-muted)]">
                No projects yet. Click{' '}
                <button
                  type="button"
                  onClick={() => {
                    setManagerOpen(false);
                    setCreatorOpen(true);
                  }}
                  className="cursor-pointer font-semibold text-[var(--amber-light)] underline-offset-2 hover:underline"
                >
                  + New Project
                </button>
                .
              </div>
            ) : (
              (['active', 'paused', 'done'] as const).map((status) => {
                const list = groupedProjects[status];
                if (list.length === 0) {
                  return null;
                }
                return (
                  <div key={status} className="flex flex-col gap-0.5">
                    <div className="flex items-center justify-between px-1.5 pt-1 pb-0.5 font-mono text-[9.5px] uppercase tracking-[0.07em] text-[var(--text-muted)]">
                      <span>{STATUS_META[status].label}</span>
                      <span className="hud-tabular">{list.length}</span>
                    </div>

                    {list.map((project) => {
                      const isActive = project.id === activeProjectId;
                      const isEditing = editingId === project.id;
                      const isConfirmingDelete = confirmDeleteId === project.id;

                      if (isEditing) {
                        return (
                          <div
                            key={project.id}
                            className="rounded-[6px] border border-[var(--amber-border)] bg-[#0f1216] p-2"
                          >
                            <input
                              type="text"
                              value={editName}
                              maxLength={HUD_LIMITS.PROJECT_NAME_MAX}
                              autoFocus
                              onChange={(event) =>
                                setEditName(event.target.value)
                              }
                              onKeyDown={(event) => {
                                if (event.key === 'Enter') {
                                  event.preventDefault();
                                  void handleSaveEdit(project);
                                }
                              }}
                              className="mb-2 w-full rounded-[4px] border border-[rgba(255,255,255,0.12)] bg-[#14171c] px-2 py-1 text-[11.5px] text-[var(--text-primary)] focus:border-[var(--amber-border)] focus:outline-none"
                            />

                            {onSetWorkspacePath ? (
                              <div className="mb-2 flex items-center gap-1 rounded-[4px] border border-[rgba(255,255,255,0.10)] bg-[#14171c] px-1.5 py-1 focus-within:border-[var(--amber-border)]">
                                <FolderGit2
                                  className="h-3 w-3 shrink-0 text-[var(--text-muted)]"
                                  aria-hidden="true"
                                />
                                <input
                                  type="text"
                                  value={editWorkspacePath}
                                  maxLength={HUD_LIMITS.WORKSPACE_PATH_MAX}
                                  onChange={(event) =>
                                    setEditWorkspacePath(event.target.value)
                                  }
                                  onKeyDown={(event) => {
                                    if (event.key === 'Enter') {
                                      event.preventDefault();
                                      void handleSaveEdit(project);
                                    }
                                  }}
                                  placeholder="Workspace path (optional)..."
                                  aria-label="Workspace path"
                                  className="min-w-0 flex-1 bg-transparent font-mono text-[10.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
                                />
                                {editWorkspacePath.length > 0 ? (
                                  <button
                                    type="button"
                                    onClick={() => setEditWorkspacePath('')}
                                    aria-label="Clear workspace path"
                                    title="Clear workspace path"
                                    className="inline-flex h-4 w-4 shrink-0 cursor-pointer items-center justify-center rounded-[3px] text-[var(--text-muted)] hover:bg-white/10 hover:text-[var(--text-primary)]"
                                  >
                                    <X className="h-2.5 w-2.5" />
                                  </button>
                                ) : null}
                              </div>
                            ) : null}

                            <div className="mb-2 flex items-center justify-between gap-2">
                              <div className="flex items-center gap-1">
                                {PROJECT_COLORS.map((option) => {
                                  const selected =
                                    editColor.toUpperCase() ===
                                    option.hex.toUpperCase();
                                  return (
                                    <button
                                      key={option.id}
                                      type="button"
                                      aria-label={option.label}
                                      onClick={() => setEditColor(option.hex)}
                                      className="inline-flex h-5 w-5 cursor-pointer items-center justify-center rounded-full hover:bg-white/5"
                                    >
                                      <ProjectDot
                                        color={option.hex}
                                        size="md"
                                        ring={selected}
                                      />
                                    </button>
                                  );
                                })}
                              </div>

                              <div className="flex items-center gap-0.5 rounded-[5px] border border-[rgba(255,255,255,0.08)] bg-[#14171c] p-0.5">
                                {(['active', 'paused', 'done'] as const).map(
                                  (candidateStatus) => (
                                    <button
                                      key={candidateStatus}
                                      type="button"
                                      onClick={() =>
                                        setEditStatus(candidateStatus)
                                      }
                                      className={`cursor-pointer rounded-[3.5px] px-1.5 py-[1px] font-mono text-[9.5px] transition-colors ${
                                        editStatus === candidateStatus
                                          ? 'bg-[var(--surface-active)] font-semibold text-[var(--text-primary)]'
                                          : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                                      }`}
                                    >
                                      {STATUS_META[candidateStatus].label}
                                    </button>
                                  ),
                                )}
                              </div>
                            </div>

                            <div className="flex justify-end gap-1.5">
                              <button
                                type="button"
                                onClick={() => setEditingId(null)}
                                className="cursor-pointer rounded-[4px] px-2 py-0.5 text-[10.5px] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]"
                              >
                                Cancel
                              </button>
                              <button
                                type="button"
                                disabled={submitting || !editName.trim()}
                                onClick={() => void handleSaveEdit(project)}
                                className="inline-flex cursor-pointer items-center gap-1 rounded-[4px] border border-[var(--amber-border)] bg-[var(--amber-dim)] px-2 py-0.5 text-[10.5px] font-semibold text-[var(--amber-light)] hover:bg-[rgba(245,158,11,0.24)] disabled:opacity-50"
                              >
                                <Check className="h-2.5 w-2.5" />
                                Save
                              </button>
                            </div>
                          </div>
                        );
                      }

                      if (isConfirmingDelete) {
                        const totalTasks =
                          project.openTaskCount + project.doneTaskCount;
                        return (
                          <div
                            key={project.id}
                            className="flex items-center justify-between gap-2 rounded-[6px] border border-[rgba(252,165,165,0.32)] bg-[rgba(252,165,165,0.08)] px-2 py-1.5"
                          >
                            <span
                              title={`Delete "${project.name}" and all its tasks?`}
                              className="min-w-0 flex-1 truncate text-[11px] text-[#fecaca]"
                            >
                              {totalTasks > 0
                                ? `Delete project & ${totalTasks} ${totalTasks === 1 ? 'task' : 'tasks'}?`
                                : 'Delete project and all its tasks?'}
                            </span>
                            <div className="flex shrink-0 items-center gap-1">
                              <button
                                type="button"
                                onClick={() => setConfirmDeleteId(null)}
                                className="cursor-pointer rounded-[4px] px-1.5 py-0.5 text-[10.5px] text-[var(--text-secondary)] hover:bg-white/10"
                              >
                                Cancel
                              </button>
                              <button
                                type="button"
                                disabled={submitting}
                                onClick={() =>
                                  void handleConfirmDelete(project.id)
                                }
                                className="cursor-pointer rounded-[4px] border border-[rgba(252,165,165,0.45)] bg-[rgba(239,68,68,0.22)] px-2 py-0.5 text-[10.5px] font-semibold text-[#fecaca] hover:bg-[rgba(239,68,68,0.34)] disabled:opacity-50"
                              >
                                Confirm
                              </button>
                            </div>
                          </div>
                        );
                      }

                      return (
                        <div
                          key={project.id}
                          className={`group flex items-center gap-1.5 rounded-[6px] border px-2 py-1 transition-colors ${
                            isActive
                              ? 'border-[rgba(255,255,255,0.14)] bg-[var(--surface-active)]'
                              : 'border-transparent hover:border-[rgba(255,255,255,0.07)] hover:bg-[var(--surface-hover)]'
                          }`}
                        >
                          <button
                            type="button"
                            onClick={() => {
                              onSelectProject(project.id);
                              setManagerOpen(false);
                            }}
                            className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 text-left"
                          >
                            <ProjectDot color={project.color} size="md" />
                            <span className="truncate text-[11.5px] font-medium text-[var(--text-primary)]">
                              {project.name}
                            </span>
                            <span
                              className={`shrink-0 rounded-[4px] border px-1 py-[0.5px] font-mono text-[9px] ${STATUS_META[project.status].badgeClass}`}
                            >
                              {STATUS_META[project.status].label}
                            </span>
                            {project.workspacePath ? (
                              <span
                                title={`Workspace: ${project.workspacePath}`}
                                className="inline-flex shrink-0 items-center text-[var(--text-muted)]"
                              >
                                <FolderGit2
                                  className="h-3 w-3"
                                  aria-hidden="true"
                                />
                              </span>
                            ) : null}
                          </button>

                          <span className="hud-tabular shrink-0 font-mono text-[10px] text-[var(--text-muted)]">
                            {project.openTaskCount}
                          </span>

                          <div className="flex shrink-0 items-center gap-0.5 opacity-70 transition-opacity group-hover:opacity-100">
                            <IconButton
                              size="xs"
                              label={`Edit ${project.name}`}
                              onClick={() => startEditing(project)}
                            >
                              <Pencil className="h-2.5 w-2.5" />
                            </IconButton>
                            <IconButton
                              size="xs"
                              variant="danger"
                              label={`Delete ${project.name}`}
                              onClick={() => {
                                setEditingId(null);
                                setConfirmDeleteId(project.id);
                              }}
                            >
                              <Trash2 className="h-2.5 w-2.5" />
                            </IconButton>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                );
              })
            )}
          </div>
        </div>
      )}
    </div>
  );
}
