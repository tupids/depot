require "../../spec_helper"

# src/routes/public/retrieve.cr
describe "GET /-/file/:filename" do
  server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port, checksums: true) }
  after_all { server.stop }

  image = PatchyTest.fixture("empty.jpg")

  it "serves the stored bytes" do
    upload = JSON.parse(server.upload([{"empty.jpg", image}]).body)

    response = server.raw_get("/-/file/#{upload["id"].as_s}.jpg")

    response.status.should eq(200)
    response.body.to_slice.should eq(image)
  end

  it "answers 304 when the ETag matches the stored checksum" do
    upload = JSON.parse(server.upload([{"empty.jpg", image}]).body)
    headers = HTTP::Headers{"If-None-Match" => upload["checksum"].as_s}

    server.get("/-/file/#{upload["id"].as_s}.jpg", headers: headers).status_code.should eq(304)
  end

  it "answers 404 for a file that does not exist" do
    server.raw_get("/-/file/NOPE.jpg").status.should eq(404)
  end
end
