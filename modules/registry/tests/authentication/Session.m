#import "Session.h"

@implementation FixtureSession {
    ASWebAuthenticationSessionCompletionHandler _completion;
    NSURL *_url;
}
- (instancetype)initWithURL:(NSURL *)url callbackURLScheme:(NSString *)scheme
          completionHandler:(ASWebAuthenticationSessionCompletionHandler)completionHandler {
    self = [super init];
    _completion = [completionHandler copy];
    _url = url;
    return self;
}
- (BOOL)start {
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0), ^{
        dispatch_assert_queue_not(dispatch_get_main_queue());
        NSURLComponents *request = [NSURLComponents componentsWithURL:self->_url resolvingAgainstBaseURL:NO];
        NSString *state = nil;
        NSString *base = @"org.example.auth://return";
        for (NSURLQueryItem *item in request.queryItems) {
            if ([item.name isEqual:@"state"]) state = item.value;
        }
        if ([request.path isEqual:@"/cancel"]) {
            self->_completion(nil, [NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorCancelled userInfo:nil]);
            return;
        }
        NSCAssert(state.length, @"Missing state on outgoing request");
        if ([request.path isEqual:@"/mismatch"]) state = @"wrong";
        if ([request.path isEqual:@"/route"]) base = @"org.example.auth://elsewhere";
        if ([request.path isEqual:@"/slash"]) base = @"org.example.auth://return/";
        NSString *reply = [NSString stringWithFormat:@"%@?state=%@&code=fixture", base, state];
        if ([request.path isEqual:@"/duplicate"]) reply = [reply stringByAppendingFormat:@"&state=%@", state];
        if ([request.path isEqual:@"/fragment"]) reply = [reply stringByAppendingString:@"#wrong"];
        self->_completion([NSURL URLWithString:reply], nil);
    });
    return YES;
}
- (void)cancel {}
@end
