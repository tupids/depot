module Database::IPS
  extend self
  Log = ::Log.for(self)
  include Utils::DB

  # -------------------
  #  Insert / Delete
  # -------------------

  def insert(ip : IPInfo) : DB::ExecResult
    request = <<-SQL
      INSERT OR IGNORE
      INTO #{TABLE_NAME}
      VALUES ($1, $2, $3)
      SQL

    SQL.exec(request, *ip.to_tuple)
  end

  def delete(ip : String) : Nil
    request = <<-SQL
      DELETE
      FROM #{TABLE_NAME}
      WHERE ip = ?
      SQL

    SQL.exec(request, ip)
  end

  # -------------------
  #  Select
  # -------------------

  def select(ip : String) : IPInfo?
    request = <<-SQL
      SELECT *
      FROM #{TABLE_NAME}
      WHERE ip = ?
      SQL

    SQL.query_one?(request, ip, as: IPInfo)
  end

  # -------------------
  #  Update
  # -------------------

  def increase_count(ip : IPInfo) : Nil
    request = <<-SQL
      UPDATE #{TABLE_NAME}
      SET count = count + 1
      WHERE ip = $1
      SQL

    SQL.exec(request, ip.ip)
  end
end
