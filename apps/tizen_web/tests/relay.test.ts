import { describe, expect, it } from 'vitest';
import { allowRelayMessage } from '../src/core/relay';

describe('relay restrictions', () => {
  it('blocks sources and settings controls for child profiles', () => {
    expect(allowRelayMessage(true, 'home', false, 'source')).toBe(false);
    expect(allowRelayMessage(true, 'settings', false, 'key')).toBe(false);
    expect(allowRelayMessage(true, 'home', true, 'text')).toBe(false);
    expect(allowRelayMessage(true, 'home', false, 'key')).toBe(true);
    expect(allowRelayMessage(false, 'settings', false, 'source')).toBe(true);
  });
});
