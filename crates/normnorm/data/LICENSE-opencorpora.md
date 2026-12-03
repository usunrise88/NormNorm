# The morphological dictionary

`morph.bin` is compiled by `tools/build_morph.py` from the OpenCorpora dictionary (version 0.92, revision 417150) in the form
distributed by the `pymorphy3-dicts-ru` package (2.4.417150.4580142).

* Source: OpenCorpora, <https://opencorpora.org>, "Open corpus of the Russian language".
* Licence of the data: **Creative Commons Attribution-ShareAlike 3.0 Unported (CC BY-SA 3.0)**,
  <https://creativecommons.org/licenses/by-sa/3.0/>.
* `morph.bin` is an adaptation of that data (stems, paradigms and tags in a compact binary form). It stays under CC BY-SA 3.0:
  keep this notice with it, credit OpenCorpora, and pass any changed version on under the same licence.

The licence of the data does not extend to the Rust code that reads it; that code is `MIT OR Apache-2.0`, as the rest of
the crate. A build that must not contain the data can leave `src/agreement` and `src/dict.rs` out.
