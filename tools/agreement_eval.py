#!/usr/bin/env python3
"""Measures the agreement stage on texts of your own (nothing of them is stored): its false changes and what it finds.

    python tools/agreement_eval.py false-positives reply1.txt docs/*.md   # how often it rewrites correct text
    python tools/agreement_eval.py recall reply1.txt docs/*.md            # how often it undoes a planted error

Texts are plain files or markdown (code blocks, tables and lists are skipped, a paragraph is one line). Run
`cargo build --release` first. The `recall` command also needs `pip install pymorphy3 pymorphy3-dicts-ru` (it plants the errors).

false-positives: the stage runs over text that is supposed to be right; every change it makes is suspect. The number to watch is
changes per 1000 words, and the printed sample is where to look for a class of mistakes.

recall: one word of a correct sentence is replaced by another form of the same word (case of a noun, gender or number of an
adjective, number of a verb). "Restored" is the sentence coming back as it was, "only reported" is a finding without a single
correction. Some replaced forms are right in their place too, so the figures are a lower bound.
"""
import argparse
import collections
import difflib
import os
import random
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, 'target', 'release', 'normnorm.exe' if sys.platform == 'win32' else 'normnorm')
CYR = re.compile('[а-яё]', re.I)


def normalize(lines, *flags):
    data = ''.join(line + '\n' for line in lines).encode('utf-8')
    p = subprocess.run([BIN, '--lines', '--no-core', *flags], input=data, capture_output=True, timeout=3600)
    if p.returncode != 0:
        sys.exit(p.stderr.decode('utf-8', 'replace')[-500:])
    return p.stdout.decode('utf-8').split('\n')[:len(lines)]


def paragraphs(paths):
    """One string per paragraph; code spans become {x}, so the sentence around them keeps its shape."""
    for path in paths:
        code, para = False, []
        for line in open(path, encoding='utf-8', errors='replace').read().splitlines() + ['']:
            if line.strip().startswith('```'):
                code = not code
                para = []
                continue
            plain = re.sub(r'\*\*|\*|\[|\]\([^)]*\)', ' ', re.sub(r'`[^`]*`', '{x}', line)).strip()
            if code or '|' in plain or not plain or re.match(r'^(#|[-*] |\d+[.)] )', line.strip()):
                text = ' '.join(para)
                if len(CYR.findall(text)) > 30 and len(CYR.findall(text)) > 3 * len(re.findall('[a-z]', text, re.I)):
                    yield text
                para = []
                continue
            para.append(plain)


def false_positives(args):
    lines = list(paragraphs(args.files))
    got = normalize(lines, '--agreement', 'fix')
    words = sum(len(line.split()) for line in lines)
    changes = []
    for a, b in zip(lines, got):
        if a == b:
            continue
        wa, wb = a.split(), b.split()
        for tag, i1, i2, j1, j2 in difflib.SequenceMatcher(None, wa, wb, autojunk=False).get_opcodes():
            if tag != 'equal':
                changes.append('%s => %s   | %s' % (' '.join(wa[i1:i2]), ' '.join(wb[j1:j2]), ' '.join(wa[max(0, i1 - 5):i2 + 4])))
    print('%d words, %d changes = %.2f per 1000 words' % (words, len(changes), 1000 * len(changes) / max(words, 1)))
    random.seed(args.seed)
    for change in random.sample(changes, min(args.sample, len(changes))):
        print('  ' + change)


def recall(args):
    import pymorphy3

    morph = pymorphy3.MorphAnalyzer()
    rng = random.Random(args.seed)
    cases = ['nomn', 'gent', 'datv', 'accs', 'ablt', 'loct']
    pool = []
    for para in paragraphs(args.files):
        for s in re.split(r'(?<=[.!?])\s+(?=[А-ЯЁ])', para):
            if 6 <= len(s.split()) <= 28 and not re.search(r'[A-Za-z0-9{}<>=§№_/\\«»"()]', s):
                pool.append(s)
    rng.shuffle(pool)

    def plant(sentence):
        tokens = list(re.finditer(r'[А-Яа-яЁё]{3,}', sentence))
        rng.shuffle(tokens)
        for m in tokens[:6]:
            parses = morph.parse(m.group(0))
            p, tag = parses[0], parses[0].tag
            if p.score < 0.9 or len(parses) > 3:
                continue
            if p.tag.POS == 'NOUN' and tag.case and tag.number:
                kind, target = 'noun: case', {rng.choice([c for c in cases if c != tag.case]), tag.number}
            elif p.tag.POS in ('ADJF', 'PRTF') and tag.case and tag.number:
                kind = 'adjective: gender/number/case'
                if tag.number == 'plur':
                    target = {'sing', rng.choice(['masc', 'femn', 'neut']), tag.case}
                else:
                    target = {rng.choice([g for g in ('masc', 'femn', 'neut') if g != tag.gender]), 'sing', tag.case}
            elif p.tag.POS == 'VERB' and tag.person == '3per' and tag.tense in ('pres', 'futr'):
                kind, target = 'verb, 3rd person: number', {'plur' if tag.number == 'sing' else 'sing', '3per'}
            else:
                continue
            form = p.inflect(target)
            if form is None or form.word == m.group(0).lower():
                continue
            word = form.word[0].upper() + form.word[1:] if m.group(0)[0].isupper() else form.word
            return sentence[:m.start()] + word + sentence[m.end():], kind
        return None

    planted = []
    for s in pool:
        c = plant(s)
        if c:
            planted.append((s,) + c)
        if len(planted) >= args.count:
            break
    got = normalize([c[1] for c in planted], '--agreement', 'fix')
    stats = collections.defaultdict(collections.Counter)
    for (original, bad, kind), g in zip(planted, got):
        stats[kind]['total'] += 1
        if g == original:
            stats[kind]['restored'] += 1
        elif g != bad:
            stats[kind]['fixed another way'] += 1
        else:
            r = subprocess.run([BIN, '--no-core', '--agreement', 'check', '--explain'], input=bad.encode('utf-8'), capture_output=True)
            stats[kind]['only reported' if b'issue' in r.stderr else 'not found'] += 1
    print('%d planted errors in %d correct sentences' % (len(planted), len(pool)))
    for kind, c in sorted(stats.items()) + [('all', sum(stats.values(), collections.Counter()))]:
        print('  %-30s %5d   ' % (kind, c['total']) + '  '.join(
            '%s %4.1f%%' % (k, 100 * c[k] / c['total']) for k in ('restored', 'only reported', 'fixed another way', 'not found')))


if __name__ == '__main__':
    if not os.path.exists(BIN):
        sys.exit('%s not found: run `cargo build --release` first' % BIN)
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest='command', required=True)
    fp = sub.add_parser('false-positives')
    fp.add_argument('files', nargs='+')
    fp.add_argument('--sample', type=int, default=20)
    fp.add_argument('--seed', type=int, default=1)
    fp.set_defaults(run=false_positives)
    rc = sub.add_parser('recall')
    rc.add_argument('files', nargs='+')
    rc.add_argument('--count', type=int, default=1000)
    rc.add_argument('--seed', type=int, default=1)
    rc.set_defaults(run=recall)
    args = parser.parse_args()
    args.run(args)
