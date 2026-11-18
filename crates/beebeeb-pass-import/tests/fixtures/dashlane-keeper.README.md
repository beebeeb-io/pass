# Dashlane and Keeper fixtures

Hand-made, no real data. Shapes follow the vendors' documented exports (reconstructed from the docs, not
exported from a live account; the URLs below were not re-fetched when the fixtures were written):

- Dashlane: https://support.dashlane.com/hc/en-us/articles/202625092-Export-your-data-from-Dashlane
  (CSV zip with one file per type: `dashlane/*.csv`, zipped by the test; JSON: `dashlane.json`).
- Keeper: https://docs.keeper.io/en/user-guides/export-and-reports/export-records
  (CSV has no header row, custom fields as trailing name/value pairs: `keeper.csv`; JSON export with
  `records` and `shared_folders`: `keeper.json`).
