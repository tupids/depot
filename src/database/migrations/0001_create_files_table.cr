module Database::Migrations::Migrations
  class CreateFilesTable < Database::Migrations::Migration
    version 1
    required true
    automatic true

    def up(conn : DB::Connection)
      conn.exec(<<-SQL
        CREATE TABLE IF NOT EXISTS files
        (
          original_filename text not null,
          filename text not null,
          extension text not null,
          uploaded_at integer not null,
          checksum text,
          ip text not null,
          delete_key text not null,
          thumbnail text,
          PRIMARY KEY(filename)
        )
        SQL
      )
    end
  end
end
