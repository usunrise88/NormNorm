#!/usr/bin/env python3
"""Compiles the OpenCorpora morphological dictionary into crates/normnorm/data/morph.bin.

The input is the dictionary shipped by the `pymorphy3-dicts-ru` package (build-time only, nothing of it is needed at run time):

    pip install pymorphy3 pymorphy3-dicts-ru
    python tools/build_morph.py

The data comes from OpenCorpora (https://opencorpora.org) and is licensed CC BY-SA; the compiled file is an adaptation of it
and carries the same licence, see crates/normnorm/data/LICENSE-opencorpora.md.

Format (little endian; every table is read in place, nothing is parsed at start-up):

    "NNMD" u32 version
    suffixes   u32 n, u32 offsets[n+1], u32 size, bytes
    tags       u32 n, u32 bits[n]
    paradigms  u32 n, u32 offsets[n+1], u32 entries, (u16 suffix, u16 tag)[entries]    entry 0 is the lemma form, the rest
                                                                                        sorted by suffix with "ё" as "е"
    lexemes    u32 n, u32 offsets[n+1], u16 paradigm[n], u32 size, stem bytes           sorted by the stem with "ё" read as "е"

A letter is one byte: "а".."я" = 1..32, "ё" = 33, "-" = 34.
"""
import struct
import sys
from pathlib import Path

import pymorphy3

OUT = Path(__file__).resolve().parent.parent / 'crates' / 'normnorm' / 'data' / 'morph.bin'
VERSION = 1

# Bit layout of a tag; src/dict.rs reads the same.
POS = ['', 'NOUN', 'ADJF', 'ADJS', 'COMP', 'VERB', 'INFN', 'PRTF', 'PRTS', 'GRND', 'NUMR', 'ADVB', 'NPRO', 'PRED', 'PREP', 'CONJ',
       'PRCL', 'INTJ']
CASE = ['', 'nomn', 'gent', 'datv', 'accs', 'ablt', 'loct', 'voct', 'gen2', 'acc2', 'loc2']
NUMBER = ['', 'sing', 'plur']
GENDER = ['', 'masc', 'femn', 'neut', 'ms-f']
ANIMACY = ['', 'anim', 'inan']
PERSON = ['', '1per', '2per', '3per']
TENSE = ['', 'past', 'pres', 'futr']
MOOD = ['', 'indc', 'impr']
TRANS = ['', 'tran', 'intr']
FIELDS = [(POS, 0, 5), (CASE, 5, 4), (NUMBER, 9, 2), (GENDER, 11, 3), (ANIMACY, 14, 2), (PERSON, 16, 2), (TENSE, 18, 2),
          (MOOD, 20, 2), (TRANS, 22, 2)]
FLAGS = {  # bit: grammemes that set it
    24: ('Apro',),
    25: ('Name', 'Surn', 'Patr', 'Geox', 'Orgn', 'Trad'),
    26: ('Surn',),
    27: ('Erro', 'Dist', 'Arch', 'Slng', 'Infr', 'Supr', 'V-be', 'V-bi', 'V-ey', 'V-oy', 'V-ej'),
    28: ('Abbr', 'Init'),
    29: ('Pltm',),
    30: ('Fixd',),
    31: ('Anum', 'Poss'),
}


def tag_bits(grammemes):
    bits = 0
    for names, shift, _width in FIELDS:
        for value, name in enumerate(names):
            if name and name in grammemes:
                bits |= value << shift
    for bit, names in FLAGS.items():
        if any(n in grammemes for n in names):
            bits |= 1 << bit
    return bits


def encode(text):
    out = bytearray()
    for c in text:
        if 'а' <= c <= 'я':
            out.append(ord(c) - ord('а') + 1)
        elif c == 'ё':
            out.append(33)
        elif c == '-':
            out.append(34)
        else:
            return None
    return bytes(out)


def fold(encoded):
    """The search key: "ё" is "е"."""
    return encoded.replace(bytes([33]), bytes([6]))


def main():
    morph = pymorphy3.MorphAnalyzer()
    d = morph.dictionary

    suffixes, suffix_ids = [], {}
    tags, tag_ids = [], {}
    paradigms, paradigm_ids = [], {}
    lexemes = {}  # (stem, paradigm) -> None, keeps one of identical homonyms

    def intern(value, table, ids):
        if value not in ids:
            ids[value] = len(table)
            table.append(value)
        return ids[value]

    def paradigm_of(pid):
        if pid in paradigm_ids:
            return paradigm_ids[pid]
        info = d.build_paradigm_info(pid)
        entries = []
        for prefix, tag, suffix in info:
            code = encode(suffix)
            if prefix or code is None:  # "по-/наи-" comparatives are not needed for agreement
                continue
            entries.append((intern(code, suffixes, suffix_ids), intern(tag_bits(tag.grammemes), tags, tag_ids)))
        result = None
        if entries and not info[0][0]:
            # the lemma stays first; the rest is sorted by the searched ending, so a lookup can bisect it
            ordered_entries = entries[:1] + sorted(entries[1:], key=lambda e: (fold(suffixes[e[0]]), suffixes[e[0]]))
            result = intern(tuple(ordered_entries), paradigms, {p: i for i, p in enumerate(paradigms)})
        paradigm_ids[pid] = result
        return result

    for word, (pid, idx) in d.words.iteritems():
        if idx != 0:
            continue
        paradigm = paradigm_of(pid)
        if paradigm is None:
            continue
        _prefix, _tag, suffix = d.build_paradigm_info(pid)[0]
        stem = encode(word[: len(word) - len(suffix)])
        if stem is None:
            continue
        lexemes[(stem, paradigm)] = None

    ordered = sorted(lexemes, key=lambda item: (fold(item[0]), item[0], item[1]))
    if max(len(suffixes), len(tags), len(paradigms)) > 0xFFFF:
        sys.exit('a table no longer fits 16-bit identifiers')

    def blob(parts):
        offsets, total = [0], 0
        for part in parts:
            total += len(part)
            offsets.append(total)
        return struct.pack('<%dI' % len(offsets), *offsets), b''.join(parts)

    out = bytearray(b'NNMD' + struct.pack('<I', VERSION))
    offsets, data = blob(suffixes)
    out += struct.pack('<I', len(suffixes)) + offsets + struct.pack('<I', len(data)) + data
    out += struct.pack('<I', len(tags)) + struct.pack('<%dI' % len(tags), *tags)
    starts, total = [0], 0
    for paradigm in paradigms:
        total += len(paradigm)
        starts.append(total)
    out += struct.pack('<I', len(paradigms)) + struct.pack('<%dI' % len(starts), *starts) + struct.pack('<I', total)
    for paradigm in paradigms:
        for suffix, tag in paradigm:
            out += struct.pack('<HH', suffix, tag)
    offsets, data = blob([stem for stem, _ in ordered])
    out += struct.pack('<I', len(ordered)) + offsets
    out += struct.pack('<%dH' % len(ordered), *[p for _, p in ordered])
    out += struct.pack('<I', len(data)) + data

    OUT.write_bytes(out)
    meta = d.meta
    print('OpenCorpora %s rev. %s: %d lexemes, %d paradigms, %d paradigm entries, %d suffixes, %d tags -> %s, %.1f MB'
          % (meta.get('source_version'), meta.get('source_revision'), len(ordered), len(paradigms), total, len(suffixes), len(tags),
             OUT.name, len(out) / 1e6))


if __name__ == '__main__':
    main()
