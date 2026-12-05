require "../../spec_helper"

# src/routes/public/upload.cr
describe "POST /upload" do
  server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port, checksums: true) }
  after_all { server.stop }

  image = PatchyTest.fixture("empty.jpg")

  it "stores the file and returns its links" do
    response = server.upload([{"empty.jpg", image}])

    response.status_code.should eq(200)
    body = JSON.parse(response.body)
    body["id"].as_s.size.should eq(5)
    body["ext"].as_s.should eq(".jpg")
    body["name"].as_s.should eq("empty.jpg")
    body["deleteKey"].as_s.size.should eq(10)
    body["checksum"].as_s.size.should eq(40)
    server.stored_files.size.should eq(1)
  end

  it "rejects an empty file" do
    server.upload([{"empty.bin", Bytes.new(0, 0)}]).status_code.should eq(403)
  end

  it "rejects a request without a file part" do
    headers = HTTP::Headers{"Content-Type" => "multipart/form-data; boundary=nope"}

    server.post("/upload", headers: headers).status_code.should be >= 400
  end
end
