# WooCommerce sample catalogue

[woocommerce-products.csv](woocommerce-products.csv) is an unmodified copy of
[WooCommerce’s sample_products.csv](https://github.com/woocommerce/woocommerce/blob/9e62fb58b8ee0c4bb888262e462cbae6fc7c4fdc/plugins/woocommerce/sample-data/sample_products.csv).
WooCommerce [ships this data with its plugin](https://woocommerce.com/document/importing-woocommerce-sample-data/).
The source revision is `9e62fb58b8ee0c4bb888262e462cbae6fc7c4fdc`.
The file’s SHA-256 is `1d6f48b6f33fdc04615a9722c59f8cb8a07ed62e94a1dc3237313983d1884721`.

**Copyright 2015 by the contributors.** The sample retains WooCommerce’s
[upstream terms](https://github.com/woocommerce/woocommerce/blob/9e62fb58b8ee0c4bb888262e462cbae6fc7c4fdc/plugins/woocommerce/license.txt),
GNU GPL version 3 or later. Keep the [full license and notices](LICENSE-WooCommerce.txt)
with the CSV when redistributing it. The storefront’s MIT license covers its original code.

## How 25 rows become 18 pickup items

| Source rows | What appears in the local shop |
| --- | --- |
| 11 visible physical products | One item per SKU. |
| 2 variable parents | The child SKUs inherit the parent category. Parents have no price of their own. |
| 7 variations | Each keeps its SKU, name and price. Blank short descriptions use the supplied color and logo choices. No extra sizes or combinations are generated. |
| 1 hidden product | Excluded from the catalogue, stock lookups and checkout. |
| 2 virtual downloads | Skipped because pickup cannot deliver a file. |
| 1 grouped product | Skipped because it links existing items and has no separate price. |
| 1 external product | Skipped because it uses another checkout. |

The demo uses the last segment of each category path. It applies the five
unscheduled sale prices on eligible items and treats the amounts as CAD. The
CSV specifies neither a currency nor numerical stock counts. Every eligible
item has its in-stock flag set, so the demo **simulates three units per SKU**.
Restarting the disposable `import-demo` restores those counts.
In `baskrel dev`, orders persist when local PostgreSQL is available. The importer never fetches remote images,
downloads or external products.

## Importing a separate file

Only the bundled sample and byte-identical copies receive this treatment.
Keep edits in a separate file outside the repository. For a custom CSV, start
with the [simple product example](../tests/legacy.csv) and the
[WooCommerce field reference](https://github.com/woocommerce/woocommerce/wiki/Product-CSV-Import-Schema).
Use published, fully visible simple products with one flat category, a unique
URL-safe SKU, an explicit whole stock count, a stock flag and a regular CAD
price. Leave sale prices empty and disable backorders and individual purchase
limits. Keep the header row, including the short description column. The
importer reports invalid rows and rejects the entire batch on error.
