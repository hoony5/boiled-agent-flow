PRAGMA foreign_keys = ON;

CREATE TABLE index_metadata (
  name TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE source_documents (
  id INTEGER PRIMARY KEY,
  skill_name TEXT NOT NULL,
  source_path TEXT NOT NULL UNIQUE,
  kind TEXT NOT NULL CHECK (kind IN ('skill','reference','script')),
  source_sha256 TEXT NOT NULL,
  source_bytes INTEGER NOT NULL,
  description TEXT NOT NULL,
  description_origin TEXT NOT NULL,
  metadata_json TEXT NOT NULL
);

CREATE TABLE source_chunks (
  chunk_row INTEGER PRIMARY KEY,
  chunk_id TEXT NOT NULL UNIQUE,
  source_id INTEGER NOT NULL REFERENCES source_documents(id),
  ordinal INTEGER NOT NULL,
  heading_path_json TEXT NOT NULL,
  start_line INTEGER NOT NULL,
  end_line INTEGER NOT NULL,
  start_char INTEGER NOT NULL,
  end_char INTEGER NOT NULL,
  start_byte INTEGER NOT NULL,
  end_byte INTEGER NOT NULL,
  content_sha256 TEXT NOT NULL,
  content TEXT NOT NULL,
  facets_json TEXT NOT NULL,
  UNIQUE(source_id, ordinal)
);

CREATE TABLE chunk_facets (
  chunk_id TEXT NOT NULL REFERENCES source_chunks(chunk_id),
  dimension TEXT NOT NULL,
  evidence_json TEXT NOT NULL,
  PRIMARY KEY (chunk_id, dimension)
);

CREATE TABLE chunk_relations (
  from_chunk TEXT NOT NULL REFERENCES source_chunks(chunk_id),
  relation TEXT NOT NULL CHECK (relation IN ('next_section','parent_section','declared_reference')),
  target_chunk TEXT REFERENCES source_chunks(chunk_id),
  target_path TEXT,
  basis TEXT NOT NULL,
  PRIMARY KEY (from_chunk, relation, target_chunk, target_path)
);

CREATE TABLE chunk_projection (
  rowid INTEGER PRIMARY KEY REFERENCES source_chunks(chunk_row),
  heading TEXT NOT NULL,
  facets TEXT NOT NULL
);

CREATE VIEW chunk_fts_content_view AS
  SELECT c.chunk_row AS rowid,c.chunk_id,s.skill_name,s.description,p.heading,p.facets,c.content
  FROM source_chunks c JOIN source_documents s ON s.id=c.source_id
  JOIN chunk_projection p ON p.rowid=c.chunk_row;

CREATE VIRTUAL TABLE chunk_fts USING fts5(
  chunk_id UNINDEXED, skill_name, description, heading, facets, content,
  content = 'chunk_fts_content_view', content_rowid = 'rowid',
  tokenize = 'unicode61 remove_diacritics 2'
);

CREATE INDEX idx_chunk_source ON source_chunks(source_id, ordinal);
CREATE INDEX idx_source_skill ON source_documents(skill_name);
CREATE INDEX idx_facet_dimension ON chunk_facets(dimension);
CREATE INDEX idx_relation_target ON chunk_relations(target_chunk);
