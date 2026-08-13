import DOMPurify from 'dompurify';

function escapeHtml(value: string) {
  return value
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#039;');
}

function inlineMarkup(value: string) {
  return value
    .replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
    .replace(/`([^`]+)`/g, '<code>$1</code>')
    .replace(/\[([^\]]+)]\(([^)]+)\)/g, '<a href="$2">$1</a>');
}

export function renderMarkdown(source: string) {
  const html = escapeHtml(source)
    .split(/\r?\n/)
    .map((line) => {
      if (line.startsWith('### ')) return `<h3>${inlineMarkup(line.slice(4))}</h3>`;
      if (line.startsWith('## ')) return `<h2>${inlineMarkup(line.slice(3))}</h2>`;
      if (line.startsWith('# ')) return `<h1>${inlineMarkup(line.slice(2))}</h1>`;
      if (line.startsWith('- ')) return `<li>${inlineMarkup(line.slice(2))}</li>`;
      return line ? `<p>${inlineMarkup(line)}</p>` : '';
    })
    .join('');

  return DOMPurify.sanitize(html, {
    ALLOWED_TAGS: ['a', 'code', 'h1', 'h2', 'h3', 'li', 'p', 'strong'],
    ALLOWED_ATTR: ['href'],
    ALLOW_UNKNOWN_PROTOCOLS: false,
  });
}
