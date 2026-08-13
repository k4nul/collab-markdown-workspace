import { describe, expect, it } from 'vitest';

import { renderMarkdown } from './renderMarkdown';

describe('renderMarkdown', () => {
  it('renders supported Markdown without preserving executable markup', () => {
    const html = renderMarkdown(
      '# Safe\n<script>alert(1)</script> **bold** [bad](javascript:alert(2))',
    );

    expect(html).toContain('<h1>Safe</h1>');
    expect(html).toContain('<strong>bold</strong>');
    expect(html).not.toContain('<script');
    expect(html).not.toContain('href="javascript:');
  });

  it('escapes event handlers before sanitizing', () => {
    const html = renderMarkdown('<img src=x onerror=alert(1)>');

    expect(html).toContain('&lt;img src=x onerror=alert(1)&gt;');
    expect(html).not.toContain('<img');
  });
});
