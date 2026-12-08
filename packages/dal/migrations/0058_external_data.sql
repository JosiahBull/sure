-- Replace the category-mapping table (0057) with data rules can read.
--
-- An import now records what its source said about a transaction in `external_data` (JSON:
-- source, type, category, group, merchant, merchant_website), and ordinary rules match on it.
-- The mappings become built-in rules: one per destination category, each guarded by
-- `category_id == null` so it only files what nothing else has, and placed after every other
-- rule (priority 1000). They are plain rows: edit, disable or delete them on the rules page.

ALTER TABLE transactions ADD COLUMN external_data TEXT
    CHECK (external_data IS NULL OR json_valid(external_data));

-- A fallback still waiting for its rule pass would be lost with the column; finish it.
UPDATE transactions SET category_id = pending_category_id
 WHERE category_id IS NULL AND pending_category_id IS NOT NULL;
DROP INDEX idx_transactions_pending_category;
ALTER TABLE transactions DROP COLUMN pending_category_id;
DROP TABLE category_mappings;

-- Labels and where they go. A destination is the label's own category if it still exists
-- (`label` under a parent named `label_group`, or top-level when that is ''), else the
-- consolidated `summary_name`, else the group's own top-level category. A label that resolves
-- to nothing gets no rule, and nothing here creates a category or touches a transaction.
--
-- Akahu sends a leaf NZFCC category, so its group-level names are not labels of their own.
-- "Financial asset brokers, exchanges, and managed funds" is left out on purpose: buying
-- shares and paying a broker's fee look the same from the label. The last seven are what the
-- ASB and Sharesies importers emit, and resolve to the same-named category as before 0.11.
--
-- The expression is exactly what the rule builder writes for "Category is not set and Source
-- category is any of …" (case-insensitive, so lower-cased), so each rule opens in the builder
-- rather than as custom conditions. Labels must not contain a single quote: zen-expression
-- strings have no escape.
WITH labels(label_group, label, summary_name) AS (VALUES
    ('Lifestyle', 'Air transport services', 'Travel'),
    ('Transport', 'Automotive parts and accessories', 'Transport'),
    ('Transport', 'Automotive repair and servicing', 'Transport'),
    ('Food', 'Bakeries', 'Eating out'),
    ('Professional Services', 'Bank fees and charges', 'Interest & fees'),
    ('Lifestyle', 'Bars, pubs, nightclubs', 'Alcohol'),
    ('Transport', 'Bicycle stores, rentals, and repairs', 'Transport'),
    ('Education', 'Book stores', 'Education & books'),
    ('Household', 'Building supplies', 'Home & household'),
    ('Transport', 'Bus and shuttle transport services', 'Transport'),
    ('Professional Services', 'Business software and cloud services', 'Professional services'),
    ('Lifestyle', 'Cafes and restaurants', 'Eating out'),
    ('Lifestyle', 'Cinemas', 'Entertainment & hobbies'),
    ('Appearance', 'Clothing stores', 'Clothing'),
    ('Food', 'Convenience stores', 'Groceries'),
    ('Lifestyle', 'Cosmetic, health spas, and relaxation massage services', 'Personal care'),
    ('Lifestyle', 'Digital gaming products and services', 'Entertainment & hobbies'),
    ('Health', 'Doctors and physicians', 'Health'),
    ('Utilities', 'Electricity services', 'Utilities & insurance'),
    ('Household', 'Electronic and appliance stores', 'Home & household'),
    ('Lifestyle', 'Events and tickets (not elsewhere classified)', 'Entertainment & hobbies'),
    ('Appearance', 'Fabric, sewing, knitting, and related supplies', 'Entertainment & hobbies'),
    ('Lifestyle', 'Fast food stores', 'Eating out'),
    ('Lifestyle', 'Floral supplies and services', 'Gifts & giving'),
    ('Transport', 'Fuel stations', 'Transport'),
    ('Household', 'General retail stores', 'Home & household'),
    ('Lifestyle', 'Gift and souvenir stores', 'Gifts & giving'),
    ('Health', 'Gyms, fitness, aquatic facilities, yoga, pilates', 'Fitness'),
    ('Appearance', 'Haircuts and treatments', 'Personal care'),
    ('Household', 'Home furnishing and repair stores', 'Home & household'),
    ('Lifestyle', 'Hotels, motels, and other temporary accommodation', 'Travel'),
    ('Household', 'Insurance', 'Utilities & insurance'),
    ('', 'Interest charged', 'Interest & fees'),
    ('Utilities', 'Internet services', 'Utilities & insurance'),
    ('Household', 'Laundry and drycleaning', 'Home & household'),
    ('Education', 'Libraries', 'Education & books'),
    ('Lifestyle', 'Liquor stores', 'Alcohol'),
    ('Housing', 'Local government', 'Housing'),
    ('Food', 'Meal kit stores', 'Groceries'),
    ('Lifestyle', 'Media and entertainment streaming services', 'Subscriptions'),
    ('Transport', 'Parking services', 'Transport'),
    ('Household', 'Pets and related supplies, accommodation, and services', 'Pets'),
    ('Health', 'Pharmacies', 'Health'),
    ('Appearance', 'Secondhand and opportunity stores', 'Home & household'),
    ('Appearance', 'Shoe stores', 'Clothing'),
    ('Food', 'Specialty food stores', 'Groceries'),
    ('Lifestyle', 'Sports equipment and supplies', 'Entertainment & hobbies'),
    ('Household', 'Stationery and office supplies', 'Home & household'),
    ('Food', 'Supermarkets and grocery stores', 'Groceries'),
    ('Professional Services', 'Tax payments', 'Taxes'),
    ('Transport', 'Taxi, rideshare, and on-demand transport services', 'Transport'),
    ('Utilities', 'Telecommunication services', 'Utilities & insurance'),
    ('Transport', 'Transport services (not elsewhere classified)', 'Transport'),
    ('Education', 'Universities, professional schools, and other tertiary education', 'Education & books'),
    ('Household', 'Waste and recycling services', 'Utilities & insurance'),
    ('Utilities', 'Water services', 'Utilities & insurance'),
    ('Lifestyle', 'Welfare and charity', 'Gifts & giving'),
    ('Food', 'Ice cream, gelato, nut, and confectionary stores', 'Eating out'),
    ('Lifestyle', 'Wineries, breweries, and distilleries', 'Alcohol'),
    ('Household', 'Variety stores', 'Home & household'),
    ('Household', 'Painting supplies and services', 'Home & household'),
    ('Professional Services', 'National government services', 'Professional services'),
    ('', 'Subscriptions', 'Subscriptions'),
    ('Professional Services', 'Postal services', 'Professional services'),
    ('Health', 'Veterinary services', 'Pets'),
    ('Lifestyle', 'Airports', 'Travel'),
    ('Professional Services', 'Membership organisations (not elsewhere classified)', 'Subscriptions'),
    ('Transport', 'Car and motorcycle rentals', 'Travel'),
    ('', 'Transfer', NULL),
    ('', 'Loan principal', NULL),
    ('', 'Interest earned', NULL),
    ('', 'Loan interest', 'Interest & fees'),
    ('Investment income', 'Dividends', NULL),
    ('Investment income', 'Distributions', NULL),
    ('Investment income', 'Other investment income', NULL)
),
resolved AS (
    SELECT l.label,
           COALESCE(
               (SELECT c.id FROM categories c LEFT JOIN categories p ON p.id = c.parent_id
                 WHERE c.name = l.label COLLATE NOCASE
                   AND COALESCE(p.name, '') = l.label_group COLLATE NOCASE
                 ORDER BY c.id LIMIT 1),
               (SELECT c.id FROM categories c
                 WHERE c.name = l.summary_name COLLATE NOCASE AND c.parent_id IS NULL
                 ORDER BY c.id LIMIT 1),
               (SELECT c.id FROM categories c
                 WHERE l.label_group != '' AND c.name = l.label_group COLLATE NOCASE
                   AND c.parent_id IS NULL
                 ORDER BY c.id LIMIT 1)
           ) AS category_id
      FROM labels l
),
grouped AS (
    SELECT r.category_id, c.name AS category_name,
           group_concat('''' || lower(r.label) || '''', ', ' ORDER BY r.label) AS label_list
      FROM resolved r JOIN categories c ON c.id = r.category_id
     GROUP BY r.category_id
)
INSERT INTO rules (name, description, expression, set_category_id,
                   overwrite_manual, stop_on_match, priority, enabled)
SELECT 'Source category → ' || g.category_name,
       'Built-in rule shipped with Sure: files a transaction by the category its source gave it, when nothing else has.',
       'category_id == null and lower(external_data.category) in [' || g.label_list || ']',
       g.category_id, 0, 1, 1000, 1
  FROM grouped g
 WHERE NOT EXISTS (SELECT 1 FROM rules WHERE name = 'Source category → ' || g.category_name)
 ORDER BY g.category_name;
