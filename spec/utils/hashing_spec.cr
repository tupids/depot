require "digest/sha1"
require "../spec_helper"
require "../../src/utils/hashing"

# src/utils/hashing.cr
describe Utils::Hashing do
  it "hashes a file with sha1" do
    dir = PatchyTest.mktempdir
    path = File.join(dir, "hello.txt")
    File.write(path, "hello")

    begin
      Utils::Hashing.hash_file(path).should eq("aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d")
    ensure
      FileUtils.rm_rf(dir)
    end
  end

  it "hashes an io the same way as a file" do
    Utils::Hashing.hash_io(IO::Memory.new("hello")).should eq("aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d")
  end
end
