import { Fragment, type ReactNode } from 'react';
import { api } from '../api/bridge';
import { useApp } from '../state/AppContext';
import { CopyButton } from './ui';
function ExternalLink({url,children}:{url:string;children:ReactNode}){const {run}=useApp();return <a href={url} onClick={e=>{e.preventDefault();void run('打开链接',()=>api.system_open_external(url));}}>{children}</a>;}
function inline(text: string): ReactNode[] {
  return text.split(/(\*\*[^*]+\*\*|`[^`]+`|\[[^\]]+\]\(https?:\/\/[^\s)]+\))/gu).map((part, i) => {
    if (part.startsWith('**') && part.endsWith('**')) return <strong key={i}>{part.slice(2, -2)}</strong>;
    if (part.startsWith('`') && part.endsWith('`')) return <code key={i}>{part.slice(1, -1)}</code>;
    const link = /^\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)$/u.exec(part);
    if (link) return <ExternalLink key={i} url={link[2]}>{link[1]}</ExternalLink>;
    return part;
  });
}
function prose(text: string): ReactNode[] {
  const blocks = text.trim().split(/\n\s*\n/gu);
  return blocks.filter(Boolean).map((block, i) => {
    if (/^#{1,4} /u.test(block)) return <h3 key={i}>{inline(block.replace(/^#{1,4} /u, ''))}</h3>;
    const lines = block.split('\n');
    if (lines.every(l => /^\s*[-*] /u.test(l))) return <ul key={i}>{lines.map((l, j) => <li key={j}>{inline(l.replace(/^\s*[-*] /u, ''))}</li>)}</ul>;
    if (lines.every(l => /^\s*\d+\. /u.test(l))) return <ol key={i}>{lines.map((l, j) => <li key={j}>{inline(l.replace(/^\s*\d+\. /u, ''))}</li>)}</ol>;
    if (block.startsWith('> ')) return <blockquote key={i}>{inline(block.replace(/^> /gmu, ''))}</blockquote>;
    return <p key={i}>{inline(block)}</p>;
  });
}
/** Text is always escaped by React; HTML and script-bearing URLs are never interpreted. */
export function Markdown({ text }: { text: string }) {
  return <div className="markdown">{text.split('```').map((part, i) => {
    if (i % 2 === 0) return <Fragment key={i}>{prose(part)}</Fragment>;
    const newline = part.indexOf('\n'), language = newline < 0 ? '' : part.slice(0, newline).trim(), code = newline < 0 ? part : part.slice(newline + 1).replace(/\n$/u, '');
    return <div className="code-block" key={i}><div className="code-header"><span>{language || 'text'}</span><CopyButton text={code} label="复制代码" /></div><pre><code>{code}</code></pre></div>;
  })}</div>;
}
