module Database::Migrations::Migrations
  class MakeIpColumnAcceptNullFilesTable < Database::Migrations::Migration
    version 5
    required true
    automatic true

    # SQLite has no `ALTER COLUMN ... DROP NOT NULL`, the table has to be
    # rebuilt. https://sqlite.org/lang_altertable.html#otheralter
    def up(conn : DB::Connection)
      conn.exec(<<-SQL
        CREATE TABLE files_new
        (
          original_filename text not null,
          filename text not null,
          extension text not null,
          uploaded_at integer not null,
          checksum text,
          ip text,
          delete_key text not null,
          thumbnail text,
          size integer,
          PRIMARY KEY(filename)
        )
        SQL
      )

      conn.exec(<<-SQL
        INSERT INTO files_new
        (original_filename, filename, extension, uploaded_at, checksum, ip, delete_key, thumbnail, size)
        SELECT original_filename, filename, extension, uploaded_at, checksum, ip, delete_key, thumbnail, size
        FROM files
        SQL
      )

      conn.exec("DROP TABLE files")

      conn.exec("ALTER TABLE files_new RENAME TO files")
    end
  end
end
