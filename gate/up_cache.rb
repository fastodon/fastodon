# Reads the cache entries Fastodon wrote, as Mastodon does after a switch back: every one a miss,
# with nothing logged. `rails runner` in upstream's image, against the up instance's Redis.
log = StringIO.new
ActiveSupport::Cache::Store.logger = Logger.new(log, level: :warn)
keys = Rails.cache.redis.with { |redis| redis.scan_each(match: 'cache:*').to_a }.sort
ours = []
other = Hash.new { |h, k| h[k] = [] }
keys.each do |key|
  raw = Rails.cache.redis.with { |redis| redis.get(key) } rescue nil
  next if raw.nil?
  if raw.b.start_with?("\x00\x11\x01".b) && raw.b.include?('Fastodon::Cache::Entry')
    ours << key.delete_prefix('cache:')
  elsif raw.b.start_with?("\x00\x11".b)
    other['rails entry'] << key
  else
    other["raw #{raw.b[0].inspect}"] << key
  end
end
puts "fastodon entries: #{ours.size}"
other.each { |kind, list| puts "#{kind}: #{list.size} #{list.first(3).inspect}" }
failures = []
ours.each do |name|
  failures << [name, :read] unless Rails.cache.read(name).nil?
  failures << [name, :exist] if Rails.cache.exist?(name)
end
failures << [:read_multi] unless Rails.cache.read_multi(*ours).empty?
# A miss runs the block; returning nil with skip_nil writes nothing.
ours.each do |name|
  rebuilt = false
  Rails.cache.fetch(name, skip_nil: true) { rebuilt = true; nil }
  failures << [name, :fetch] unless rebuilt
end
puts "failures: #{failures.inspect}"
puts "cache log: #{log.string.lines.size} lines"
puts log.string.lines.first(5)
# Control: a raw entry read as an object is what logs the warning.
log.truncate(0); log.rewind
Rails.cache.read('well_known/node_info/show')
puts "control log: #{log.string.lines.size} lines: #{log.string.strip[0, 120]}"
