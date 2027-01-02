import { describe, expect, it } from 'vitest';
import type { ProjectSummaryDto } from '../types/hud';
import {
  applyProjectCandidateToQuery,
  evaluateQuickCapture,
  parseQuickCaptureInput,
} from './quickCaptureParser';

function makeProject(
  overrides: Partial<ProjectSummaryDto> = {},
): ProjectSummaryDto {
  return {
    id: 'proj-1',
    name: 'Alpha API',
    color: '#F59E0B',
    status: 'active',
    contextNote: '',
    sortOrder: 0,
    openTaskCount: 1,
    doneTaskCount: 0,
    nextAction: null,
    updatedAt: 1_700_000_000_000,
    ...overrides,
  };
}

const PROJECTS: ProjectSummaryDto[] = [
  makeProject({ id: 'p-alpha', name: 'Alpha API', status: 'active' }),
  makeProject({ id: 'p-beta', name: 'Beta Mobile', status: 'paused' }),
  makeProject({ id: 'p-done', name: 'Gamma Archived', status: 'done' }),
];

describe('quickCaptureParser', () => {
  it('returns isCaptureMode = false for normal switcher search', () => {
    const parsed = parseQuickCaptureInput('alpha');
    expect(parsed.isCaptureMode).toBe(false);
    expect(parsed.pinAsNext).toBe(false);
    expect(parsed.projectQuery).toBeNull();
  });

  it('parses plain + task without modifiers', () => {
    const parsed = parseQuickCaptureInput('+ Buy milk');
    expect(parsed).toMatchObject({
      isCaptureMode: true,
      pinAsNext: false,
      projectQuery: null,
      title: 'Buy milk',
    });
  });

  it('parses + !task with or without space after !', () => {
    expect(parseQuickCaptureInput('+ !Fix prod crash')).toMatchObject({
      pinAsNext: true,
      projectQuery: null,
      title: 'Fix prod crash',
    });
    expect(parseQuickCaptureInput('+ ! Fix prod crash')).toMatchObject({
      pinAsNext: true,
      projectQuery: null,
      title: 'Fix prod crash',
    });
  });

  it('parses + @project task and quoted @"Multi Word" task', () => {
    expect(parseQuickCaptureInput('+ @beta Fix auth')).toMatchObject({
      pinAsNext: false,
      projectQuery: 'beta',
      title: 'Fix auth',
    });
    expect(parseQuickCaptureInput('+ @"Alpha API" Fix auth')).toMatchObject({
      pinAsNext: false,
      projectQuery: 'Alpha API',
      title: 'Fix auth',
    });
  });

  it('supports combining ! and @project in either order', () => {
    expect(parseQuickCaptureInput('+ !@beta Fix auth')).toMatchObject({
      pinAsNext: true,
      projectQuery: 'beta',
      title: 'Fix auth',
    });
    expect(parseQuickCaptureInput('+ @beta !Fix auth')).toMatchObject({
      pinAsNext: true,
      projectQuery: 'beta',
      title: 'Fix auth',
    });
    expect(parseQuickCaptureInput('+ ! @beta Fix auth')).toMatchObject({
      pinAsNext: true,
      projectQuery: 'beta',
      title: 'Fix auth',
    });
  });

  it('consumes repeated modifiers at most once and unescapes leading \\! and \\@', () => {
    expect(parseQuickCaptureInput('+ !!Fix now')).toMatchObject({
      pinAsNext: true,
      title: '!Fix now',
    });
    expect(parseQuickCaptureInput('+ @beta @alice check PR')).toMatchObject({
      projectQuery: 'beta',
      title: '@alice check PR',
    });
    expect(parseQuickCaptureInput('+ \\!important note')).toMatchObject({
      pinAsNext: false,
      title: '!important note',
    });
    expect(parseQuickCaptureInput('+ \\@types/node upgrade')).toMatchObject({
      projectQuery: null,
      title: '@types/node upgrade',
    });
  });

  it('routes uniquely matching active or paused project without touching done projects', () => {
    const evalPaused = evaluateQuickCapture(
      '+ @beta Fix auth',
      PROJECTS,
      'p-alpha',
    );
    expect(evalPaused.canSubmit).toBe(true);
    expect(evalPaused.effectiveTitle).toBe('Fix auth');
    expect(evalPaused.resolution).toEqual({
      kind: 'matched',
      project: PROJECTS[1],
      viaModifier: true,
    });
  });

  it('falls back safely to literal text in active project when @project is ambiguous or unmatched', () => {
    const twoApis = [
      makeProject({ id: 'p-1', name: 'Alpha API', status: 'active' }),
      makeProject({ id: 'p-2', name: 'API Gateway', status: 'paused' }),
    ];

    const ambiguous = evaluateQuickCapture('+ @api Fix auth', twoApis, 'p-1');
    expect(ambiguous.canSubmit).toBe(true);
    expect(ambiguous.effectiveTitle).toBe('@api Fix auth');
    expect(ambiguous.resolution.kind).toBe('fallback_literal');
    if (ambiguous.resolution.kind === 'fallback_literal') {
      expect(ambiguous.resolution.reason).toBe('ambiguous');
      expect(ambiguous.resolution.project.id).toBe('p-1');
      expect(ambiguous.resolution.candidates).toHaveLength(2);
    }

    const doneMatch = evaluateQuickCapture('+ @gamma Fix', PROJECTS, 'p-alpha');
    expect(doneMatch.canSubmit).toBe(true);
    expect(doneMatch.effectiveTitle).toBe('@gamma Fix');
    expect(doneMatch.resolution.kind).toBe('fallback_literal');
    if (doneMatch.resolution.kind === 'fallback_literal') {
      expect(doneMatch.resolution.reason).toBe('not_found');
      expect(doneMatch.resolution.matchedDoneProjects).toHaveLength(1);
    }
  });

  it('allows explicit unique @project capture even when activeProjectId is null', () => {
    const evalNoActive = evaluateQuickCapture(
      '+ @beta Fix auth',
      PROJECTS,
      null,
    );
    expect(evalNoActive.canSubmit).toBe(true);
    expect(evalNoActive.resolution).toEqual({
      kind: 'matched',
      project: PROJECTS[1],
      viaModifier: true,
    });

    const plainNoActive = evaluateQuickCapture('+ Buy milk', PROJECTS, null);
    expect(plainNoActive.canSubmit).toBe(false);
    expect(plainNoActive.validationError).toBe(
      'No active project to add task to.',
    );
  });

  it('enforces empty title and 240-char parsed title limit', () => {
    expect(evaluateQuickCapture('+ !', PROJECTS, 'p-alpha').canSubmit).toBe(
      false,
    );
    expect(evaluateQuickCapture('+ @beta', PROJECTS, 'p-alpha').canSubmit).toBe(
      false,
    );
    expect(
      evaluateQuickCapture(`+ !${'a'.repeat(240)}`, PROJECTS, 'p-alpha')
        .canSubmit,
    ).toBe(true);
    expect(
      evaluateQuickCapture(`+ !${'a'.repeat(241)}`, PROJECTS, 'p-alpha')
        .canSubmit,
    ).toBe(false);
  });

  it('rewrites @token via applyProjectCandidateToQuery preserving ! and title', () => {
    expect(
      applyProjectCandidateToQuery('+ !@a Fix auth', 'Beta Mobile'),
    ).toBe('+ !@"Beta Mobile" Fix auth');
    expect(applyProjectCandidateToQuery('+ @a Fix auth', 'Core')).toBe(
      '+ @Core Fix auth',
    );
  });
});
