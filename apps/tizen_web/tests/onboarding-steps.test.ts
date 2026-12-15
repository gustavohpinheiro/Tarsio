import { describe, expect, it } from 'vitest';
import { onboardingSteps } from '../src/ui/screens/onboarding';

describe('boas-vindas', () => {
  it('inclui os três números no texto dos itens', () => {
    expect(onboardingSteps('1. Primeiro passo. 2. Segundo passo. 3. Terceiro passo.'))
      .toEqual(['1. Primeiro passo.', '2. Segundo passo.', '3. Terceiro passo.']);
  });
});
