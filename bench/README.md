# Замеры NormNorm против других нормализаторов

Результаты и выводы: [docs/BENCHMARK_REPORT.md](../docs/BENCHMARK_REPORT.md). План и источники данных:
[docs/BENCHMARKS.md](../docs/BENCHMARKS.md). Сводные результаты прогона — в [results/2026-12-03/](results/2026-12-03/);
таблицы из них печатает `python -I bench/report.py --work bench/results/2026-12-03 --out tables.md`. Вывод систем по
предложениям не публикуется: на тесте Google это производное от данных под CC BY-SA.

## Что нужно

* Python 3.12 и пакеты из [requirements.txt](requirements.txt) в отдельном окружении (torch с CUDA — из индекса PyTorch).
* Rust: NormNorm и замерщик задержки.

  ```
  cargo build --release -p normnorm-cli                      # target/release/normnorm
  cargo build --release --manifest-path bench/latency/Cargo.toml
  cargo build --release -p normnorm-ffi                      # только для системы normnorm-ffi
  ```

* Веса нейросетевых систем: `python -I bench/fetch_models.py bench/work/models` — RUNorm (≈2,4 ГБ) и
  [saarus72](https://huggingface.co/saarus72/russian_text_normalizer) (≈3,3 ГБ); можно назвать одну из них:
  `... bench/work/models saarus72`. Модель saarus72 заполняет только фрагменты в квадратных скобках; разметка фрагментов
  и подстановка ответа берутся из `app.py`
  [демо автора](https://huggingface.co/spaces/saarus72/russian-text-normalization). Этот файл скачивается той же
  командой (ревизия и SHA-256 закреплены в [saarus.py](saarus.py)) и в репозиторий не копируется.
* Русская часть данных Google (Sproat & Jaitly, CC BY-SA 4.0): архив `ru_with_types.tgz` (1,5 ГБ) со страницы
  [Kaggle](https://www.kaggle.com/datasets/richardwilliamsproat/text-normalization-for-english-russian-and-polish);
  для замеров нужен файл `output-00099-of-00100`. В репозиторий данные не кладутся. Скачанный 2026-12-03 архив
  (zip с `ru_with_types.tgz` внутри, 1 500 712 466 байт):
  SHA-256 `d9ae5723b25c927c137bdbfb47a7e18476e3ef1046eefa3f8f758dc294340666`.
* Эталонные наборы ru-normalizr лежат в `eval/ru-normalizr/`.

## Запуск

```
python -I bench/accuracy.py COMMON
python -I bench/google.py COMMON --shard PATH/output-00099-of-00100 --max-lines 100007 --name google_test
python -I bench/compare.py --work bench/work --shard PATH/output-00099-of-00100    # разности с интервалами
python -I bench/speed.py COMMON --inputs bench/work/google_test_inputs.json --nn-latency bench/latency/target/release/normnorm-latency
python -I bench/report.py --work bench/work
python -I bench/chart.py --work bench/results/2026-12-03 --out docs/images        # график для README
```

`COMMON` — это `--work bench/work --models bench/work/models --nn-main target/release/normnorm`.
`--systems a,b` ограничивает список систем (результаты остальных в тех же файлах сохраняются), `--device cpu|cuda`
задаёт устройство для нейросетей в замерах точности. `speed.py` меряет в том числе объём на диске и холодный старт;
запускать его на свободной машине.

saarus72 в опубликованных замерах точности работала на процессоре в float32, как в демо (`--device cpu`): веса занимают
3,3 ГБ, и на занятой видеокарте с 8 ГБ они не помещаются. Для замера скорости на GPU в этом случае есть
`--gpu-dtype bfloat16`. Полный прогон saarus72 по тесту Google и наборам занимает на i7-12700H около двух часов.

## Правила

* Правила очистки и сравнения придуманы на рабочем файле `output-00090-of-00100`. **Ошибки на тестовой части не читаются**,
  пока меняются правила нормализатора или подсчёта: иначе тест перестаёт быть тестом.
* Все системы получают один и тот же текст, склеенный из токенов эталона, и сравниваются одним и тем же способом.
* Наборы, по которым кто-то настраивал свои правила, подписаны как «домашние».

## Что как считается

`google.py`: совпадение слов без учёта регистра, «ё» и пунктуации; не учитываются «и» после «целых» и «одна» перед
«тысяча/миллион/миллиард» (дело вкуса). Токены выравниваются по самой длинной общей подпоследовательности слов.
Не считаются: латиница, записанная в эталоне по буквам; токены без озвучки; и два семейства заведомо неверного
эталона — «432 с.» (страницы), прочитанное как секунды, и «1st», прочитанное как «стоун». «Та же форма» — слова совпали
буква в букву; «то же значение» — совпали словарные формы слов (то есть число названо верно, а падеж или род могут
отличаться).
