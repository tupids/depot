module Utils::DB
  extend self
  Log = ::Log.for(self)

  macro included
    private TABLE_NAME = {{ @type.name.stringify.split("::").last.downcase }}
  end

  def exists?(table_name : String) : Bool?
    request = <<-SQL
      SELECT EXISTS
      (
        SELECT 1 FROM
        sqlite_schema
        WHERE type = 'table'
        AND name = ?
      )
      SQL

    SQL.query_one(request, table_name, as: Bool?)
  end
end
