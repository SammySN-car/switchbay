// @vitest-environment jsdom
import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import type { rpc } from '../rpc';
import Drawer from './Drawer.svelte';

it('pages backwards, filters by kind and renders only normalized timeline fields', async () => {
  const call = vi.fn(async (_method: string, params: { kinds?: string[]; beforeEventId?: number }) => ({
    events: [{
      eventId: params.beforeEventId ? 10 : 11, sessionId: 'ses_1', summary: params.beforeEventId ? 'Earlier event' : 'Tool requested',
      at: 12345, kind: params.kinds?.[0] ?? 'tool_request', source: 'hook', data: { payload: 'hidden secret fixture' },
    }],
    hasMore: !params.beforeEventId,
  }));
  render(Drawer, { props: { sessionId: 'ses_1', name: 'Work session', call: call as typeof rpc, onclose: vi.fn() } });
  await screen.findByText('Tool requested');
  expect(screen.getByTitle('Source: hook')).toBeTruthy();
  expect(screen.queryByText(/hidden secret fixture/)).toBeNull();
  await fireEvent.click(screen.getByRole('button', { name: 'Load older events' }));
  await screen.findByText('Earlier event');
  expect(call).toHaveBeenCalledWith('session.timeline', { sessionId: 'ses_1', limit: 100, beforeEventId: 11 });
  await fireEvent.change(screen.getByLabelText('Event kind'), { target: { value: 'state' } });
  expect(call).toHaveBeenLastCalledWith('session.timeline', { sessionId: 'ses_1', limit: 100, kinds: ['state'] });
});
